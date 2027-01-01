//! A trusted host owns one supervisor per authenticated caller and task.
//! No process IDs or paths from the caller are used to reconnect.
use super::endpoint::{closed, denied};
use super::*;
use crate::program::{
    session::{Chunk, Done, Grant, Request, Session},
    Cause, Detail, Program, Reason, Stage,
};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::Instant,
};
const OPS: [&str; 6] = [
    "jobs.claim",
    "jobs.start",
    "jobs.inspect",
    "jobs.next",
    "jobs.acknowledge",
    "jobs.stop",
];
const MAX_LOG: u64 = 64 * 1024 * 1024;
const MAX_EVENTS: usize = 16384;

pub struct JobPolicy {
    pub caller: Vec<u8>,
    pub supervisor: Vec<u8>,
    pub task: String,
    pub program: PathBuf,
    pub keys: Vec<OsString>,
    pub directory: Option<(String, PathBuf)>,
    pub supervised: bool,
}
pub struct JobSupervisor {
    root: Option<Root>,
    policy: JobPolicy,
    grant: Grant,
    log: Mutex<Journal>,
}
struct Journal {
    file: File,
    length: u64,
    failed: bool,
    entries: Vec<Entry>,
    active: Option<Arc<Stop>>,
    heartbeat: Option<Instant>,
}
struct Entry {
    intent: Vec<u8>,
    operation: String,
    lease: Vec<u8>,
    events: Vec<Event>,
    acknowledged: bool,
    failure: Option<Vec<u8>>,
}
struct Event {
    phase: Vec<u8>,
    channel: Option<u32>,
    data: Vec<u8>,
}
fn phase(tag: u32) -> Vec<u8> {
    let mut out = Output::default();
    system::choice(&mut out, tag);
    out.0
}
fn completion(done: Done) -> Vec<u8> {
    let mut out = Output::default();
    out.u32(4).record(|o| {
        o.record(|o| {
            system_program::status(o, done.status);
            o.option(&done.reason, |o, r| system::choice(o, *r));
            o.0.extend(done.cut.map(u8::from));
        })
    });
    out.0
}
fn start_error(mut d: Detail) -> Vec<u8> {
    d.operation = OPS[1];
    let Reply::Done(v) = system_program::failure(
        &d,
        d.failure.unwrap_or_else(|| Cause::library(Reason::Failed)),
    ) else {
        unreachable!()
    };
    v
}
fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
fn full() -> io::Error {
    io::ErrorKind::StorageFull.into()
}
fn error(member: usize, e: io::Error) -> Vec<u8> {
    if member == 1 {
        let mut detail = Detail::before(
            Stage::Start,
            if e.kind() == io::ErrorKind::PermissionDenied {
                Cause::denied()
            } else {
                Cause::io(&e)
            },
        );
        if !matches!(
            e.kind(),
            io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy
        ) {
            detail.started = None;
        }
        start_error(detail)
    } else {
        problem(OPS[member], e, None, None)
    }
}
fn intent(data: &[u8]) -> ResultIo<(String, String, Request, bool)> {
    let mut input = section(&mut Input::new(data))?;
    let task = input.string().ok_or_else(bad)?;
    let operation = input.string().ok_or_else(bad)?;
    if task.trim().is_empty()
        || operation.trim().is_empty()
        || operation.len() > 256
        || data.len() > 65536
    {
        return Err(bad());
    }
    let body = input.take(4).ok_or_else(bad)?;
    let n = u32::from_le_bytes(body.try_into().unwrap()) as usize;
    let mut raw = body.to_vec();
    raw.extend_from_slice(input.take(n).ok_or_else(bad)?);
    let r = super::sessions::request(&raw)?;
    Ok((task, operation, r, case(&mut input)?.0 == 1))
}
impl Entry {
    fn tag(&self) -> u8 {
        self.events.last().map_or(0, |e| e.phase[0])
    }
    fn progress(&self, out: &mut Output) {
        out.record(|o| {
            o.0.extend(&self.lease);
            o.i64(self.events.len() as u64);
            if let Some(e) = self.events.last() {
                o.0.extend(&e.phase)
            } else {
                system::choice(o, 0)
            }
            o.0.push(self.acknowledged.into());
        })
    }
    fn update(&self, n: usize, out: &mut Output) {
        let e = &self.events[n];
        out.0.push(1);
        out.record(|o| {
            o.0.extend(&self.lease);
            o.i64(n as u64 + 1);
            o.0.extend(&e.phase);
            o.option(&e.channel, |o, c| system::choice(o, *c));
            o.bytes(&e.data);
        })
    }
}
impl JobPolicy {
    fn header(&self) -> Vec<u8> {
        let mut out = Output(b"XJOB1".to_vec());
        out.bytes(&self.caller)
            .bytes(&self.supervisor)
            .string(&self.task)
            .bytes(self.program.as_os_str().as_encoded_bytes());
        out.0.push(self.supervised.into());
        out.option(&self.directory, |o, (key, path)| {
            o.string(key).bytes(path.as_os_str().as_encoded_bytes());
        });
        for k in &self.keys {
            out.bytes(k.as_encoded_bytes());
        }
        out.0
    }
    fn entry(&self, data: Vec<u8>, generation: u64) -> ResultIo<Entry> {
        let (task, operation, _, supervised) = intent(&data)?;
        if task != self.task || supervised && !self.supervised {
            return Err(denied());
        }
        let mut out = Output::default();
        out.record(|o| {
            o.bytes(&self.caller)
                .bytes(&self.supervisor)
                .i64(generation)
                .string(&task)
                .string(&operation);
        });
        Ok(Entry {
            intent: data,
            operation,
            lease: out.0,
            events: vec![],
            acknowledged: false,
            failure: None,
        })
    }
}
impl Journal {
    // Detect torn records and accidental edits. Access control is provided by
    // the trusted host's private directory, not by this checksum.
    fn check(tag: u8, data: &[u8]) -> u32 {
        data.iter().fold(u32::from(tag) + 1, |s, b| {
            s.wrapping_mul(16777619) ^ u32::from(*b)
        })
    }
    fn append(&mut self, tag: u8, body: &[u8]) -> ResultIo<()> {
        if self.failed {
            return Err(invalid());
        }
        let len = body.len() + 5;
        if self.length + len as u64 + 4 > MAX_LOG {
            return Err(full());
        }
        self.failed = true;
        if self.file.metadata()?.len() != self.length {
            return Err(invalid());
        }
        self.file.write_all(&(len as u32).to_le_bytes())?;
        self.file.write_all(&[tag])?;
        self.file.write_all(body)?;
        self.file.write_all(&Self::check(tag, body).to_le_bytes())?;
        self.file.sync_all()?;
        self.length += len as u64 + 4;
        // Commit the end offset separately, so losing even a whole trailing
        // record cannot silently turn a started operation into a reservation.
        self.file.rewind()?;
        self.file.write_all(&self.length.to_le_bytes())?;
        self.file.sync_all()?;
        self.file.seek(SeekFrom::Start(self.length))?;
        self.failed = false;
        Ok(())
    }
    fn event(&mut self, tag: u8, body: &[u8]) -> ResultIo<()> {
        let item = self.entries.last_mut().ok_or_else(invalid)?;
        if item.events.len() >= MAX_EVENTS || item.acknowledged {
            return Err(invalid());
        }
        let old = item.tag();
        let mut event = Event {
            phase: phase(tag.into()),
            channel: None,
            data: vec![],
        };
        match tag {
            1 if old == 0 && body.is_empty() => {}
            2 if old == 1 && body.is_empty() => {}
            3 if matches!(old, 1 | 2) => {
                if !body.is_empty() {
                    item.failure = Some(body.to_vec())
                }
            }
            4 if matches!(old, 0 | 2) && body.first() == Some(&4) => event.phase = body.to_vec(),
            5..=7 if old == 2 && !body.is_empty() && body.len() <= 65536 => {
                event.phase = phase(2);
                event.channel = Some((tag - 5).into());
                event.data = body.to_vec()
            }
            8 if old == 4 && body.is_empty() => {
                item.acknowledged = true;
                return Ok(());
            }
            _ => return Err(invalid()),
        }
        item.events.push(event);
        Ok(())
    }
    fn publish(&mut self, tag: u8, data: &[u8]) -> ResultIo<()> {
        self.append(tag, data)?;
        if let Err(e) = self.event(tag, data) {
            self.failed = true;
            return Err(e);
        }
        Ok(())
    }
    fn load(&mut self, policy: &JobPolicy, header: &[u8]) -> ResultIo<()> {
        if self.length <= 8 || self.length > MAX_LOG {
            return Err(invalid());
        }
        let mut bytes = vec![0; self.length as usize];
        self.file.read_exact(&mut bytes)?;
        if bytes[..8] != self.length.to_le_bytes() {
            return Err(invalid());
        }
        let mut at = 8;
        while at < bytes.len() {
            let n = u32::from_le_bytes(
                bytes
                    .get(at..at + 4)
                    .ok_or_else(invalid)?
                    .try_into()
                    .unwrap(),
            ) as usize;
            let block = bytes.get(at + 4..at + 4 + n).ok_or_else(invalid)?;
            if n < 5 {
                return Err(invalid());
            }
            let tag = block[0];
            let data = &block[1..n - 4];
            if block[n - 4..] != Self::check(tag, data).to_le_bytes() {
                return Err(invalid());
            }
            if at == 8 {
                if tag != 9 || data != header {
                    return Err(denied());
                }
            } else if tag == 0 {
                if self.entries.last().is_some_and(|e| !e.acknowledged)
                    || self.entries.len() >= 1024
                {
                    return Err(invalid());
                }
                self.entries
                    .push(policy.entry(data.to_vec(), self.entries.len() as u64 + 1)?)
            } else {
                self.event(tag, data)?
            }
            at += 4 + n;
        }
        if self
            .entries
            .last()
            .is_some_and(|e| matches!(e.tag(), 1 | 2))
        {
            self.publish(3, &[])?
        }
        Ok(())
    }
}
impl JobSupervisor {
    /// Never create a missing history during recovery.
    pub fn create(path: &Path, policy: JobPolicy) -> ResultIo<Arc<Self>> {
        Self::open(path, policy, true)
    }
    pub fn recover(path: &Path, policy: JobPolicy) -> ResultIo<Arc<Self>> {
        Self::open(path, policy, false)
    }
    fn open(path: &Path, policy: JobPolicy, create: bool) -> ResultIo<Arc<Self>> {
        let root = policy
            .directory
            .as_ref()
            .map(|(_, path)| Root::directory(path, Default::default()))
            .transpose()?;
        let mut header = Output(policy.header());
        if let Some(root) = &root {
            let (volume, id) = root.directory_identity()?;
            header.i64(volume).bytes(&id);
        }
        if policy.caller.is_empty()
            || policy.supervisor.is_empty()
            || policy.task.trim().is_empty()
            || header.0.len() > 65536
        {
            return Err(bad());
        }
        let grant = Grant {
            program: Program::open(&policy.program).map_err(io::Error::other)?,
            keys: policy.keys.clone(),
            signals: false,
        };
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(create);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let mut file = options.open(path)?;
        if !file.metadata()?.is_file() {
            return Err(denied());
        }
        file.try_lock()?;
        if create {
            file.write_all(&[0; 8])?
        }
        let mut log = Journal {
            length: file.metadata()?.len(),
            file,
            failed: false,
            entries: vec![],
            active: None,
            heartbeat: None,
        };
        if create {
            log.append(9, &header.0)?
        } else {
            log.load(&policy, &header.0)?
        }
        Ok(Arc::new(Self {
            root,
            policy,
            grant,
            log: Mutex::new(log),
        }))
    }
    pub fn heartbeat_age(&self) -> Option<Duration> {
        self.log.lock().unwrap().heartbeat.map(|t| t.elapsed())
    }
    fn directory(&self, site: &Site) -> ResultIo<x_files::objects::WorkingDirectory> {
        let (_, path) = self.policy.directory.as_ref().ok_or_else(denied)?;
        let root = self.root.as_ref().ok_or_else(denied)?;
        match &site.what {
            What::Folder(f, _) if f.root() == path => {}
            What::Objects(Kind::Changes, watch, ..)
                if watch.directory_identity()? == root.directory_identity()? => {}
            _ => return Err(denied()),
        }
        root.working_directory(path)
    }
    fn claim(&self, data: Vec<u8>, folder: Option<&Arc<Site>>) -> ResultIo<Vec<u8>> {
        let (_, op, r, _) = intent(&data)?;
        self.grant
            .validate(&r)
            .map_err(|e| match e.failure.map(|c| c.reason) {
                Some(Reason::Io(kind)) => io::Error::from(kind),
                Some(Reason::InvalidArgument | Reason::TooLarge) => bad(),
                _ => denied(),
            })?;
        if r.directory.is_some()
            && (folder.is_none()
                || r.directory.as_ref() != self.policy.directory.as_ref().map(|d| &d.0))
        {
            return Err(denied());
        }
        let _pin = if r.directory.is_some() {
            Some(self.directory(folder.ok_or_else(denied)?)?)
        } else {
            None
        };
        let mut log = self.log.lock().unwrap();
        if log.failed {
            return Err(invalid());
        }
        let new = self.policy.entry(data, log.entries.len() as u64 + 1)?;
        let mut out = Output(vec![0]);
        if let Some(e) = log.entries.iter().find(|e| e.operation == op) {
            if new.intent == e.intent {
                out.u32(1).record(|o| o.0.extend(&e.lease))
            } else {
                system::choice(&mut out, 3)
            }
        } else if log.entries.last().is_some_and(|e| !e.acknowledged) {
            system::choice(&mut out, 2)
        } else {
            if log.entries.len() >= 1024 || log.length + 131072 > MAX_LOG {
                return Err(full());
            }
            log.append(0, &new.intent)?;
            out.u32(0).record(|o| o.0.extend(&new.lease));
            log.entries.push(new)
        }
        Ok(out.0)
    }
    fn query(&self, member: usize, data: &[u8], stop: &Stop) -> ResultIo<Vec<u8>> {
        let mut input = Input::new(data);
        let n = input.count().ok_or_else(bad)?;
        let _ = input.take(n).ok_or_else(bad)?;
        let lease = &data[..n + 4];
        let sequence = if matches!(member, 3 | 4) {
            number(&mut input)? as usize
        } else {
            0
        };
        let end = if member == 3 {
            super::endpoint::deadline(&mut input)?
        } else {
            Instant::now()
        };
        loop {
            if stop.stopped() {
                return Err(closed());
            }
            let mut log = self.log.lock().unwrap();
            if log.failed {
                return Err(invalid());
            }
            let e = log
                .entries
                .iter()
                .find(|e| e.lease == lease)
                .ok_or_else(denied)?;
            let mut out = Output(vec![0]);
            match member {
                2 => e.progress(&mut out),
                3 => {
                    if sequence > e.events.len() {
                        return Err(invalid());
                    }
                    if sequence < e.events.len() {
                        e.update(sequence, &mut out)
                    } else if matches!(e.tag(), 3 | 4) || Instant::now() >= end {
                        out.0.push(0)
                    } else {
                        drop(log);
                        std::thread::sleep(
                            Duration::from_millis(3)
                                .min(end.saturating_duration_since(Instant::now())),
                        );
                        continue;
                    }
                }
                4 => {
                    if sequence != e.events.len() || e.tag() != 4 {
                        return Err(bad());
                    }
                    if !e.acknowledged {
                        log.publish(8, &[])?
                    }
                }
                5 => match e.tag() {
                    0 => log.publish(
                        4,
                        &completion(Done {
                            status: None,
                            reason: Some(0),
                            cut: [false; 2],
                        }),
                    )?,
                    1 | 2 => log.active.as_ref().ok_or_else(invalid)?.cancel(),
                    3 => return Err(invalid()),
                    _ => {}
                },
                _ => return Err(bad()),
            }
            return Ok(out.0);
        }
    }
    fn start(self: &Arc<Self>, data: &[u8], ctx: Start) -> ResultIo<Vec<u8>> {
        let mut log = self.log.lock().unwrap();
        if log.failed {
            return Err(invalid());
        }
        let e = log
            .entries
            .iter()
            .find(|e| e.lease == data)
            .ok_or_else(denied)?;
        if let Some(failure) = &e.failure {
            return Ok(failure.clone());
        }
        match e.tag() {
            0 => {}
            3 => return Err(invalid()),
            _ => return Ok(vec![0]),
        }
        let (_, _, request, supervised) = intent(&e.intent)?;
        let stop = Arc::new(Stop::default());
        let registration = ctx
            .gate
            .enter(false, stop.clone(), None)
            .ok_or_else(denied)?;
        let mut dir = None;
        let mut directory = None;
        if let Some(key) = &request.directory {
            if self.policy.directory.as_ref().map(|d| &d.0) != Some(key) {
                return Err(denied());
            }
            let folder = ctx.folder.ok_or_else(denied)?;
            directory = Some(
                folder
                    .gate
                    .enter(false, stop.clone(), None)
                    .ok_or_else(denied)?,
            );
            dir = Some(self.directory(&folder)?);
        }
        let slot = ctx
            .slots
            .try_acquire_owned()
            .map_err(|_| io::ErrorKind::ResourceBusy)?;
        log.publish(1, &[])?;
        let cancel = stop.clone();
        let started = Session::start(
            &self.grant,
            request,
            dir.as_ref().map(|d| d.path().to_owned()),
            move || {
                let _keep = &slot;
                cancel.stopped() || (!supervised && ctx.caller.stopped())
            },
        );
        let mut session = match started {
            Ok(s) => s,
            Err(e) => {
                let error = start_error(*e);
                log.publish(3, &error)?;
                return Ok(error);
            }
        };
        let _ = session.close_input();
        log.publish(2, &[])?;
        log.heartbeat = Some(Instant::now());
        let requested = Arc::new(Stop::default());
        log.active = Some(requested.clone());
        let owner = self.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("x-job".into())
            .spawn(move || {
                let _hold = (registration, directory);
                let done = owner.monitor(session, &requested);
                let mut log = owner.log.lock().unwrap();
                log.active = None;
                log.heartbeat = None;
                let result = match done {
                    Ok(d) => log.publish(4, &completion(d)),
                    Err(_) => log.publish(3, &[]),
                };
                if result.is_err() {
                    log.failed = true
                }
            })
        {
            log.active = None;
            log.heartbeat = None;
            log.publish(3, &[])?;
            return Err(e);
        }
        Ok(vec![0])
    }
    fn monitor(&self, s: Session, requested: &Stop) -> ResultIo<Done> {
        let channels: &[usize] = if s.terminal.is_some() { &[2] } else { &[0, 1] };
        loop {
            if requested.stopped() {
                s.stop(0)
            }
            let mut drained = true;
            for &i in channels {
                match s.read(i, 65536, 0, || false)? {
                    Chunk::Data(b) => {
                        drained = false;
                        let mut log = self.log.lock().unwrap();
                        if log.length + b.len() as u64 + 4096 > MAX_LOG
                            || log.entries.last().unwrap().events.len() + 2 >= MAX_EVENTS
                        {
                            return Err(full());
                        }
                        log.publish(5 + i as u8, &b)?;
                        s.consume(((i % 2) as u64) << 32 | b.len() as u64);
                    }
                    Chunk::Timeout => drained = false,
                    Chunk::Eof(_) => {}
                }
            }
            self.log.lock().unwrap().heartbeat = Some(Instant::now());
            if let Some(done) = s.join(5, || false)? {
                if drained {
                    return Ok(done);
                }
            }
        }
    }
}
struct Start {
    gate: Arc<Gate>,
    folder: Option<Arc<Site>>,
    caller: Stop,
    slots: Arc<Semaphore>,
}
impl Runtime {
    pub fn allow_supervisor(
        &self,
        strand: &str,
        key: &str,
        jobs: Arc<JobSupervisor>,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot start jobs".into());
        }
        self.install_allowed(
            strand,
            key,
            What::Supervisor(jobs, OnceLock::new()),
            false,
            wait,
        )
    }
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn jobs(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Supervisor(jobs, owner) = &site.what else {
            return Err("invalid supervisor grant".into());
        };
        if *owner.get_or_init(|| self.vm.id) != self.vm.id {
            return Err("the supervisor interface has to be granted again".into());
        }
        let jobs = jobs.clone();
        let data = Contract::Supervisor.abi().1.encode(input, mem)?;
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let (slots, folder) = {
            let st = self.vm.st();
            let folder = jobs.policy.directory.as_ref().and_then(|(key, path)| {
                let strand = st.strands.get(&self.vm.id)?;
                let requested = st.allowed.find(&strand.name, key)?;
                if let What::Objects(Kind::Changes, _, owner, ..) = &requested.site.what {
                    return (requested.site.gate.open()
                        && Call::bound(strand, key) == Some(requested.site.id)
                        && *owner.get_or_init(|| self.vm.id) == self.vm.id)
                        .then(|| requested.site.clone());
                }
                st.allowed.folders(strand, false).into_iter().find(|s| {
                    s.id == requested.site.id && matches!(&s.what,What::Folder(f,_) if f.root()==path)
                })
            });
            (st.session_slots.clone(), folder)
        };
        let caller = self.stop.clone();
        let work = net::io().spawn_blocking(move || {
            if turn.stop.stopped() {
                return None;
            }
            let result = match member {
                0 => jobs.claim(data, folder.as_ref()),
                1 => jobs.start(
                    &data,
                    Start {
                        gate: site.gate.clone(),
                        folder,
                        caller,
                        slots,
                    },
                ),
                _ => jobs.query(member, &data, &turn.stop),
            };
            Some((turn, result.unwrap_or_else(|e| error(member, e))))
        });
        let Some((turn, reply)) = work.await.map_err(|e| e.to_string())? else {
            return Ok(Reply::Cancelled);
        };
        if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(Reply::Done(reply))
    }
}
