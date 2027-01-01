//! Broker-owned local links. Tickets are never encoded into the byte stream.
use super::endpoint::{closed, deadline, denied, late, serial, wait};
use super::*;
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    sync::Weak,
};
mod wire;
const LIMIT: usize = 4194304;

pub struct LocalPort {
    wire: Mutex<Option<wire::Wire>>,
    role: usize,
    principal: Vec<u8>,
    pair: Arc<Pair>,
    view_key: Option<String>,
}
#[derive(Default)]
struct Pair {
    ends: Mutex<[Weak<End>; 2]>,
}
struct End {
    active: std::sync::atomic::AtomicBool,
    id: i64,
    gate: Arc<Gate>,
    view: Option<(StrandId, Arc<Gate>, ViewPolicy)>,
    inbox: Mutex<VecDeque<Arc<Offer>>>,
}
impl End {
    fn valid(&self) -> bool {
        self.active.load(std::sync::atomic::Ordering::Acquire)
            && self.gate.open()
            && self.view.as_ref().is_some_and(|(_, g, _)| g.open())
    }
}
impl LocalPort {
    /// One connect endpoint and one accept endpoint. Each is single use.
    pub fn pair() -> ResultIo<(Self, Self)> {
        let (a, b, principal) = wire::pair()?;
        let pair = Arc::new(Pair::default());
        let port = |role, wire| Self {
            role,
            wire: Mutex::new(Some(wire)),
            pair: pair.clone(),
            principal: principal.clone(),
            view_key: None,
        };
        Ok((port(0, a), port(1, b)))
    }
    pub fn with_views(mut self, key: &str) -> Self {
        self.view_key = Some(key.to_owned());
        self
    }
}
impl Runtime {
    pub fn allow_links(
        &self,
        strand: &str,
        key: &str,
        port: LocalPort,
        wait: Duration,
    ) -> Result<(), String> {
        self.install_allowed(strand, key, What::Links(port, OnceLock::new()), false, wait)
    }
    pub fn allow_views(
        &self,
        strand: &str,
        key: &str,
        policy: ViewPolicy,
        wait: Duration,
    ) -> Result<(), String> {
        self.install_allowed(
            strand,
            key,
            What::Views(policy, OnceLock::new()),
            false,
            wait,
        )
    }
}
#[derive(Default)]
pub(in crate::runtime::v5::allowed) struct Book {
    destinations: HashMap<i64, (Weak<End>, Weak<End>)>,
    tickets: HashMap<i64, Weak<Offer>>,
}
pub(in crate::runtime::v5::allowed) struct Link {
    wire: Option<wire::Wire>,
    principal: Vec<u8>,
    pair: Arc<Pair>,
    side: usize,
    local: Arc<End>,
    frame: Vec<u8>,
    pending: Option<Arc<Offer>>,
    book: Arc<Mutex<Book>>,
}
impl Drop for Link {
    fn drop(&mut self) {
        self.invalidate()
    }
}
impl Link {
    fn invalidate(&self) {
        self.local
            .active
            .store(false, std::sync::atomic::Ordering::Release);
        self.local.inbox.lock().unwrap().clear();
        let peer = self.pair.ends.lock().unwrap()[1 - self.side].upgrade();
        if let Some(peer) = peer {
            peer.inbox.lock().unwrap().clear();
        }
    }
    fn open(port: &LocalPort, ctx: &Context, input: &mut Input<'_>) -> ResultIo<Self> {
        if case(input)?.0 != wire::BACKEND || case(input)?.0 != port.role {
            return Err(denied());
        }
        deadline(input)?;
        let wire = port.wire.lock().unwrap().take().ok_or_else(closed)?;
        let local = Arc::new(End {
            active: true.into(),
            id: serial(),
            gate: ctx.site.gate.clone(),
            view: ctx.paired.clone(),
            inbox: Mutex::new(VecDeque::new()),
        });
        port.pair.ends.lock().unwrap()[port.role] = Arc::downgrade(&local);
        Ok(Self {
            wire: Some(wire),
            principal: port.principal.clone(),
            pair: port.pair.clone(),
            side: port.role,
            local,
            frame: vec![],
            pending: None,
            book: ctx.book.clone(),
        })
    }
    fn call(
        &mut self,
        index: usize,
        input: &mut Input<'_>,
        stop: &impl Fn() -> bool,
        out: &mut Output,
    ) -> ResultIo<Option<u64>> {
        let wire = self.wire.as_mut().ok_or_else(closed)?;
        match index {
            1 => {
                out.record(|o| {
                    o.bytes(&self.principal);
                    o.bytes(&self.local.id.to_le_bytes());
                });
            }
            2 => {
                let peer = self.pair.ends.lock().unwrap()[1 - self.side]
                    .upgrade()
                    .ok_or_else(closed)?;
                if !self.local.valid() || !peer.valid() {
                    return Err(denied());
                }
                let mut book = self.book.lock().unwrap();
                book.destinations
                    .retain(|_, (a, b)| a.strong_count() > 0 && b.strong_count() > 0);
                book.destinations.insert(
                    self.local.id,
                    (Arc::downgrade(&self.local), Arc::downgrade(&peer)),
                );
                out.i64(self.local.id as u64);
            }
            3 => {
                let data = input.bytes().ok_or_else(bad)?;
                if data.len() > LIMIT {
                    return Err(bad());
                }
                let end = deadline(input)?;
                let mut buf = (data.len() as u32).to_le_bytes().to_vec();
                buf.extend_from_slice(&data);
                let mut sent = 0;
                while sent < buf.len() {
                    match wait(end, stop, || wire.write(&buf[sent..])) {
                        Ok(Some(n)) if n > 0 => sent += n,
                        other => {
                            if sent > 0 || other.is_err() {
                                self.wire.take();
                            }
                            return Err(other.err().unwrap_or_else(late));
                        }
                    }
                }
            }
            4 => {
                let end = deadline(input)?;
                loop {
                    let need = if self.frame.len() < 4 {
                        4
                    } else {
                        let n = u32::from_le_bytes(self.frame[..4].try_into().unwrap()) as usize;
                        if n > LIMIT {
                            self.wire.take();
                            return Err(io::ErrorKind::InvalidData.into());
                        }
                        n + 4
                    };
                    if self.frame.len() == need {
                        out.u32(0).record(|o| {
                            o.bytes(&self.frame[4..]);
                        });
                        return Ok(Some(1));
                    }
                    let mut buf = [0u8; 16384];
                    let size = (need - self.frame.len()).min(buf.len());
                    match wait(end, stop, || wire.read(&mut buf[..size])) {
                        Ok(None) => {
                            system::choice(out, 1);
                            break;
                        }
                        Ok(Some(0)) if self.frame.is_empty() => {
                            system::choice(out, 2);
                            break;
                        }
                        Ok(Some(0)) => {
                            self.wire.take();
                            return Err(io::ErrorKind::UnexpectedEof.into());
                        }
                        Ok(Some(n)) => self.frame.extend_from_slice(&buf[..n]),
                        Err(e) => {
                            self.wire.take();
                            return Err(e);
                        }
                    }
                }
            }
            5 => {
                if !self.local.valid() {
                    return Err(denied());
                }
                let end = deadline(input)?;
                self.pending = wait(end, stop, || {
                    let mut q = self.local.inbox.lock().unwrap();
                    q.retain(|t| t.valid());
                    q.iter()
                        .find(|t| !t.delivered.load(std::sync::atomic::Ordering::Acquire))
                        .cloned()
                        .ok_or_else(|| io::ErrorKind::WouldBlock.into())
                })?;
                out.option(&self.pending, |o, t| {
                    o.i64(t.id as u64);
                });
                return Ok(self.pending.as_ref().map(|_| 2));
            }
            _ => return Err(bad()),
        }
        Ok(None)
    }
    fn accept(&mut self, n: u64) {
        if n == 1 {
            self.frame.clear()
        }
        if n == 2 {
            let Some(t) = self.pending.take() else { return };
            let mut book = self.book.lock().unwrap();
            book.tickets.retain(|_, t| t.strong_count() > 0);
            book.tickets.insert(t.id, Arc::downgrade(&t));
            t.delivered
                .store(true, std::sync::atomic::Ordering::Release);
        }
    }
}

/// Stable object identity. Only the host can supply a file descriptor.
/// Use a regular, non-append file and coordinate writers through this object.
pub struct ViewObject(Backing);
enum Backing {
    File(Mutex<std::fs::File>),
    Segment(Arc<x_membrane::Segment>),
}
impl ViewObject {
    /// Attach only a segment explicitly provided by the host. The name is
    /// never accepted from X. The segment's own access checks remain active.
    pub fn mapped(segment: Arc<x_membrane::Segment>) -> Arc<Self> {
        Arc::new(Self(Backing::Segment(segment)))
    }
    fn length(&self) -> ResultIo<u64> {
        match &self.0 {
            Backing::File(f) => Ok(f.lock().unwrap().metadata()?.len()),
            Backing::Segment(m) if m.closed() || m.abandoned() => Err(closed()),
            Backing::Segment(m) => Ok(m.size() as u64),
        }
    }
    pub fn new(file: std::fs::File) -> ResultIo<Arc<Self>> {
        if !file.metadata()?.is_file() {
            return Err(bad());
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
            if flags < 0 || flags & libc::O_APPEND != 0 {
                return Err(denied());
            }
        }
        Ok(Arc::new(Self(Backing::File(Mutex::new(file)))))
    }
}
#[derive(Clone)]
pub struct ViewPolicy {
    pub object: Arc<ViewObject>,
    pub bound: bool,
    pub shared: bool,
    pub update: bool,
    pub offer: bool,
    pub receive: bool,
}
#[derive(Clone, Copy)]
struct Region {
    start: u64,
    len: u64,
}
impl Region {
    fn parse(input: &mut Input<'_>) -> ResultIo<Self> {
        let mut f = section(input)?;
        Ok(Self {
            start: number(&mut f)?,
            len: number(&mut f)?,
        })
    }
    fn sub(self, r: Self) -> ResultIo<Self> {
        if r.start > self.len || r.len > self.len - r.start {
            return Err(bad());
        }
        Ok(Self {
            start: self.start + r.start,
            len: r.len,
        })
    }
}
struct Offer {
    original: Weak<()>,
    id: i64,
    from: Weak<End>,
    to: Weak<End>,
    delivered: std::sync::atomic::AtomicBool,
    region: Region,
    rights: usize,
    shared: bool,
    copy: Option<Vec<u8>>,
}
impl Offer {
    fn valid(&self) -> bool {
        self.original.strong_count() > 0
            && self.from.upgrade().is_some_and(|s| s.valid())
            && self.to.upgrade().is_some_and(|s| s.valid())
    }
}
pub(in crate::runtime::v5::allowed) struct View {
    life: Arc<()>,
    object: Arc<ViewObject>,
    region: Region,
    rights: usize,
    shared: bool,
    copy: Option<Vec<u8>>,
    origin: Option<Weak<Gate>>,
}
impl View {
    fn open(policy: &ViewPolicy, ctx: &Context, input: &mut Input<'_>) -> ResultIo<Self> {
        let (kind, mut f) = case(input)?;
        let child = Region::parse(input)?;
        let rights = case(input)?.0;
        let shared = case(input)?.0 == 1;
        if child.len == 0 || child.len > LIMIT as u64 {
            return Err(bad());
        }
        if rights == 2 && !policy.update || shared && !policy.shared {
            return Err(denied());
        }
        let object = policy.object.clone();
        let mut v = if kind == 0 {
            if !policy.bound {
                return Err(denied());
            }
            let len = object.length()?;
            let region = Region { start: 0, len }.sub(child)?;
            Self {
                life: Arc::new(()),
                object,
                region,
                rights,
                shared,
                copy: None,
                origin: None,
            }
        } else {
            if !policy.receive {
                return Err(denied());
            }
            let n = f.i64().ok_or_else(bad)?;
            let offer = ctx
                .book
                .lock()
                .unwrap()
                .tickets
                .get(&n)
                .and_then(Weak::upgrade)
                .ok_or_else(denied)?;
            let receiver = offer.to.upgrade().ok_or_else(denied)?;
            let source = offer.from.upgrade().ok_or_else(denied)?;
            if !offer.valid()
                || offer.rights < rights
                || offer.shared != shared
                || receiver.view.as_ref().unwrap().0 != ctx.site.id
            {
                return Err(denied());
            }
            let region = offer.region.sub(child)?;
            let copy = offer
                .copy
                .as_ref()
                .map(|b| b[child.start as usize..(child.start + child.len) as usize].to_vec());
            let mut queue = receiver.inbox.lock().unwrap();
            let pos = queue
                .iter()
                .position(|t| Arc::ptr_eq(t, &offer))
                .ok_or_else(denied)?;
            queue.remove(pos);
            Self {
                life: Arc::new(()),
                object,
                region,
                rights,
                shared,
                copy,
                origin: Some(Arc::downgrade(&source.view.as_ref().unwrap().1)),
            }
        };
        let _guard = v.guard(ctx.stop.clone())?;
        if v.copy.is_none() && (!shared || rights == 0) {
            v.freeze()?
        }
        if rights == 0 {
            v.origin = None
        }
        Ok(v)
    }
    fn guard(&self, stop: Arc<Stop>) -> ResultIo<Option<Turn>> {
        self.origin
            .as_ref()
            .map(|g| {
                g.upgrade()
                    .and_then(|g| g.enter(false, stop, None))
                    .ok_or_else(denied)
            })
            .transpose()
    }
    fn file(&self) -> ResultIo<std::sync::MutexGuard<'_, std::fs::File>> {
        let Backing::File(file) = &self.object.0 else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        let f = file.lock().unwrap();
        if f.metadata()?.len() < self.region.start + self.region.len {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(f)
    }
    fn read(&self, r: Region) -> ResultIo<Vec<u8>> {
        let abs = self.region.sub(r)?;
        if let Some(b) = &self.copy {
            return Ok(b[r.start as usize..(r.start + r.len) as usize].to_vec());
        }
        let mut b = vec![0; r.len as usize];
        if let Backing::Segment(m) = &self.object.0 {
            self.object.length()?;
            m.read(abs.start as usize, &mut b)
                .map_err(io::Error::other)?;
            return Ok(b);
        }
        let f = self.file()?;
        let mut done = 0;
        while done < b.len() {
            let at = abs.start + done as u64;
            #[cfg(windows)]
            let n = std::os::windows::fs::FileExt::seek_read(&*f, &mut b[done..], at)?;
            #[cfg(target_os = "linux")]
            let n = std::os::unix::fs::FileExt::read_at(&*f, &mut b[done..], at)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            done += n;
        }
        Ok(b)
    }
    fn freeze(&mut self) -> ResultIo<()> {
        if self.copy.is_none() {
            self.copy = Some(self.read(Region {
                start: 0,
                len: self.region.len,
            })?)
        }
        Ok(())
    }
    fn call(
        &mut self,
        ctx: &Context,
        index: usize,
        input: &mut Input<'_>,
        out: &mut Output,
    ) -> ResultIo<Option<u64>> {
        let _guard = self.guard(ctx.stop.clone())?;
        match index {
            1 => {
                out.bytes(&self.read(Region::parse(input)?)?);
            }
            2 => {
                if self.rights != 2 {
                    return Err(denied());
                }
                let offset = number(input)?;
                let data = input.bytes().ok_or_else(bad)?;
                let abs = self.region.sub(Region {
                    start: offset,
                    len: data.len() as u64,
                })?;
                if let Some(b) = &mut self.copy {
                    b[offset as usize..offset as usize + data.len()].copy_from_slice(&data)
                } else if let Backing::Segment(m) = &self.object.0 {
                    self.object.length()?;
                    m.write(abs.start as usize, &data)
                        .map_err(io::Error::other)?;
                } else {
                    let f = self.file()?;
                    #[cfg(windows)]
                    let n = std::os::windows::fs::FileExt::seek_write(&*f, &data, abs.start)?;
                    #[cfg(target_os = "linux")]
                    let n = std::os::unix::fs::FileExt::write_at(&*f, &data, abs.start)?;
                    if n != data.len() {
                        return Err(io::ErrorKind::WriteZero.into());
                    }
                }
            }
            3 => {
                let rights = case(input)?.0;
                if rights > self.rights {
                    return Err(denied());
                }
                if rights == 0 {
                    self.freeze()?;
                    self.origin = None
                }
                if rights < self.rights {
                    self.life = Arc::new(())
                }
                self.rights = rights;
            }
            4 => {
                self.region.sub(Region::parse(input)?)?;
                if !self.shared || self.copy.is_some() {
                    return Err(denied());
                }
                self.file()?.sync_data()?;
            }
            5 => {
                let id = input.i64().ok_or_else(bad)?;
                let r = Region::parse(input)?;
                let region = self.region.sub(r)?;
                let rights = case(input)?.0;
                if r.len == 0
                    || rights > self.rights
                    || !self.shared && rights != 0
                    || self.origin.is_some()
                {
                    return Err(denied());
                }
                let (a, b) = ctx
                    .book
                    .lock()
                    .unwrap()
                    .destinations
                    .get(&id)
                    .cloned()
                    .ok_or_else(denied)?;
                let from = a.upgrade().ok_or_else(denied)?;
                let to = b.upgrade().ok_or_else(denied)?;
                if !from.valid() || !to.valid() {
                    return Err(denied());
                }
                let (key, _, sender) = from.view.as_ref().unwrap();
                let receiver = &to.view.as_ref().unwrap().2;
                if *key != ctx.site.id
                    || !sender.offer
                    || !receiver.receive
                    || !Arc::ptr_eq(&self.object, &receiver.object)
                    || rights == 2 && !receiver.update
                    || self.shared && !receiver.shared
                {
                    return Err(denied());
                }
                let copy = if rights == 0 {
                    Some(self.read(r)?)
                } else {
                    None
                };
                let mut q = to.inbox.lock().unwrap();
                q.retain(|t| t.valid());
                if q.len() >= 8 {
                    return Err(io::ErrorKind::ResourceBusy.into());
                }
                q.push_back(Arc::new(Offer {
                    original: Arc::downgrade(&self.life),
                    id: serial(),
                    from: a,
                    to: b,
                    delivered: false.into(),
                    region,
                    rights,
                    shared: self.shared,
                    copy,
                }));
            }
            _ => return Err(bad()),
        }
        Ok(None)
    }
}
struct Context {
    site: Arc<Site>,
    book: Arc<Mutex<Book>>,
    paired: Option<(StrandId, Arc<Gate>, ViewPolicy)>,
    stop: Arc<Stop>,
}
pub(in crate::runtime::v5::allowed) enum Local {
    Link(Link),
    View(View),
}
impl Local {
    pub(in crate::runtime::v5::allowed) fn accept(&mut self, n: u64) {
        if let Self::Link(l) = self {
            l.accept(n)
        }
    }
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn ipc(
        &mut self,
        site: Arc<Site>,
        contract: Contract,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let owner = match &site.what {
            What::Links(_, o) | What::Views(_, o) => o,
            _ => return Err("invalid grant for local communication".into()),
        };
        if *owner.get_or_init(|| self.vm.id) != self.vm.id {
            return Err("the local communication interface has to be granted again".into());
        }
        let data = contract.abi().1.encode(input, mem)?;
        let op = if contract == Contract::Links {
            [
                "ipc.links.open",
                "ipc.links.peer",
                "ipc.links.destination",
                "ipc.links.send",
                "ipc.links.receive",
                "ipc.links.take_ticket",
                "ipc.links.close",
            ][member]
        } else {
            [
                "ipc.views.open",
                "ipc.views.read",
                "ipc.views.write",
                "ipc.views.restrict",
                "ipc.views.flush",
                "ipc.views.offer",
                "ipc.views.close",
            ][member]
        };
        let paired = if let What::Links(port, _) = &site.what {
            let st = self.vm.st();
            port.view_key.as_ref().and_then(|key| {
                let strand = st.strands.get(&self.vm.id)?;
                let g = st.allowed.find(&strand.name, key)?;
                let What::Views(policy, owner) = &g.site.what else {
                    return None;
                };
                (*owner.get_or_init(|| self.vm.id) == self.vm.id)
                    .then(|| (g.site.id, g.site.gate.clone(), policy.clone()))
            })
        } else {
            None
        };
        let mut ctx = Context {
            site: site.clone(),
            book: self.readers.2.clone(),
            paired,
            stop: Arc::new(self.stop.child(None)),
        };
        if member == 0 {
            let Some(seat) = site.gate.readers.reserve(self.vm.resource_owner()) else {
                return Ok(failure(op, 5, None));
            };
            let Some(turn) = self.turn(&site).await else {
                return Ok(Reply::Cancelled);
            };
            let work = net::io().spawn_blocking(move || {
                ctx.stop = turn.stop.clone();
                let stop = || turn.stop.stopped();
                if stop() {
                    return Err(closed());
                }
                let mut input = Input::new(&data);
                let state = match &ctx.site.what {
                    What::Links(port, _) => Local::Link(Link::open(port, &ctx, &mut input)?),
                    What::Views(policy, _) => Local::View(View::open(policy, &ctx, &mut input)?),
                    _ => unreachable!(),
                };
                Ok(OpenFile {
                    file: Device::Local(Box::new(state)),
                    _registration: Arc::new(turn.idle()),
                })
            });
            let file = match work.await.map_err(|e| e.to_string())? {
                Ok(file) => file,
                Err(e) => return Ok(Reply::Done(problem(op, e, None, None))),
            };
            let slot = FileSlot {
                site: site.id,
                gate: site.gate.clone(),
                idle: Mutex::new(Some(file)),
            };
            let Some(handle) = seat.publish(&self.readers.0, slot, || {
                site.gate.open() && !self.stop.stopped()
            }) else {
                return Ok(Reply::Cancelled);
            };
            let mut out = Output(vec![0]);
            out.i64(handle.id() as u64);
            self.delivery = Some(Delivery(Some(Pending::Open(handle))));
            return Ok(Reply::Done(out.0));
        }
        let id = Input::new(&data)
            .i64()
            .ok_or("missing local resource number")?;
        let found = site
            .gate
            .readers
            .find(self.vm.resource_owner(), site.id, id)
            .filter(|h| h.belongs(&self.readers.0));
        if member == 6 {
            if let Some(h) = found {
                h.close()
            }
            return Ok(Reply::Done(vec![]));
        }
        let reject = |kind| failure(op, kind, None);
        let Some(handle) = found else {
            return Ok(reject(14));
        };
        let Some(held) = handle.value.idle.lock().unwrap().take() else {
            return Ok(reject(5));
        };
        let mut loan = Loan {
            handle,
            held: Some(held),
        };
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let work = net::io().spawn_blocking(move || {
            ctx.stop = turn.stop.clone();
            let Device::Local(t) = &mut loan.held.as_mut().unwrap().file else {
                unreachable!()
            };
            let stop = || turn.stop.stopped() || loan.handle.closed();
            if stop() {
                return None;
            }
            let mut input = Input::new(&data[8..]);
            let mut out = Output(vec![0]);
            let result = match &mut **t {
                Local::Link(l) => {
                    let result = l.call(member, &mut input, &stop, &mut out);
                    if l.wire.is_none() {
                        l.invalidate()
                    }
                    result
                }
                Local::View(v) => v.call(&ctx, member, &mut input, &mut out),
            };
            if stop() {
                return None;
            }
            let (reply, next) = match result {
                Ok(n) => (out.0, n),
                Err(e) => (problem(op, e, None, None), None),
            };
            Some((turn, loan, reply, next))
        });
        let Some((turn, loan, reply, next)) = work.await.map_err(|e| e.to_string())? else {
            return Ok(Reply::Cancelled);
        };
        if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
            return Ok(Reply::Cancelled);
        }
        self.delivery = Some(Delivery(Some(Pending::Borrow(loan, next))));
        Ok(Reply::Done(reply))
    }
}
