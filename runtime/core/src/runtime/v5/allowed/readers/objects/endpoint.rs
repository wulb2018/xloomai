//! Named endpoints use a host-provided resolution table. No implicit DNS,
//! system proxy, or key injection is allowed on this path.
use super::*;
use socket2::{Domain, Socket, Type};
use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::time::Instant;
mod server;
pub use server::Service;
#[derive(Clone, Copy, PartialEq)]
pub enum NetworkPort {
    Server,
    Resolver,
    Tcp,
    Listener,
    Udp,
}
#[derive(Clone, Default)]
pub struct Network {
    pub service: Option<Arc<Service>>,
    pub roots: Vec<native_tls::Certificate>,
    pub require_tls: bool,
    pub require_proxy: bool,
    pub proxies: Vec<(String, SocketAddr)>,
    pub names: Vec<(String, IpAddr)>,
    pub targets: Vec<SocketAddr>,
    pub bindings: Vec<SocketAddr>,
    pub sources: Vec<SocketAddr>,
    pub ephemeral: bool,
    pub hops: u8,
    pub multicast: Vec<(IpAddr, String, u32)>,
    pub tcp_key: Option<String>,
}
impl Runtime {
    pub fn allow_endpoint(
        &self,
        strand: &str,
        key: &str,
        port: NetworkPort,
        policy: Network,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant network access".into());
        }
        if self.st().outbound.revoked() {
            return Err("this runtime has revoked network access".into());
        }
        if port == NetworkPort::Server && policy.service.is_none() {
            return Err("the host has no listen configuration".into());
        }
        if let Some(s) = &policy.service {
            if port != NetworkPort::Server || (policy.require_tls && s.tls.is_none()) {
                return Err("the listen configuration does not match the grant".into());
            }
            s.socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        }
        let kind = match port {
            NetworkPort::Server => Kind::Server,
            NetworkPort::Resolver => Kind::Resolver,
            NetworkPort::Tcp => Kind::Tcp,
            NetworkPort::Listener => Kind::Listener,
            NetworkPort::Udp => Kind::Udp,
        };
        self.install_allowed(
            strand,
            key,
            What::Endpoint(kind, Arc::new(policy), OnceLock::new()),
            false,
            wait,
        )
    }
}
pub(super) fn denied() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}
pub(super) fn late() -> io::Error {
    io::ErrorKind::TimedOut.into()
}
pub(super) fn closed() -> io::Error {
    io::ErrorKind::NotConnected.into()
}
fn unsupported() -> io::Error {
    io::ErrorKind::Unsupported.into()
}
fn endpoint(input: &mut Input<'_>) -> ResultIo<(String, u16)> {
    let mut f = section(input)?;
    let host = f.string().ok_or_else(bad)?;
    let port = u16::from_le_bytes(f.take(2).ok_or_else(bad)?.try_into().unwrap());
    if host.is_empty()
        || host.len() > 253
        || !host.is_ascii()
        || host
            .bytes()
            .any(|b| !b.is_ascii_alphanumeric() && !b".-:".contains(&b))
    {
        return Err(bad());
    }
    if host.parse::<IpAddr>().is_err()
        && (host.contains(':')
            || host
                .split('.')
                .any(|s| s.is_empty() || s.len() > 63 || s.starts_with('-') || s.ends_with('-'))
            || host
                .split('.')
                .all(|s| s.parse::<u64>().is_ok() || s.to_ascii_lowercase().starts_with("0x")))
    {
        return Err(bad());
    }
    Ok((host, port))
}
fn put(o: &mut Output, a: SocketAddr) {
    o.string(&a.ip().to_canonical().to_string());
    o.0.extend(a.port().to_le_bytes())
}
fn matches(list: &[String], host: &str, port: u16) -> bool {
    let literal = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let Ok(url) = url::Url::parse(&format!("http://{literal}:{port}/")) else {
        return false;
    };
    net::allowed(list, &url, &literal)
}
fn compatible(ip: IpAddr, family: usize) -> bool {
    match ip {
        IpAddr::V4(_) => matches!(family, 0 | 2),
        IpAddr::V6(v) => {
            matches!(family, 1 | 2) && v.to_ipv4_mapped().is_none() && !v.is_unicast_link_local()
        }
    }
}
struct AccessScope {
    policy: Arc<Network>,
    manifest: Vec<String>,
    host: Vec<String>,
}
impl AccessScope {
    fn authorized(&self, host: &str, port: u16) -> bool {
        matches(&self.manifest, host, port) && matches(&self.host, host, port)
    }
    fn targets(&self, host: &str, port: u16, family: usize) -> ResultIo<Vec<SocketAddr>> {
        if port == 0 || !self.authorized(host, port) {
            return Err(denied());
        }
        let mut result = vec![];
        let mut candidates = vec![];
        if let Ok(ip) = host.parse::<IpAddr>() {
            candidates.push(ip)
        } else {
            for (key, ip) in &self.policy.names {
                if key.eq_ignore_ascii_case(host) {
                    candidates.push(*ip)
                }
            }
        }
        for ip in candidates {
            if !compatible(ip, family) {
                continue;
            }
            let addr = SocketAddr::new(ip, port);
            if !self
                .policy
                .targets
                .iter()
                .any(|s| s.ip() == ip && (s.port() == 0 || s.port() == port))
                || !self.authorized(&ip.to_string(), port)
            {
                return Err(denied());
            }
            if !result.contains(&addr) {
                result.push(addr)
            }
        }
        Ok(result)
    }
    fn source(&self, a: SocketAddr) -> bool {
        let ip = a.ip().to_canonical();
        compatible(ip, 2)
            && self
                .policy
                .sources
                .iter()
                .any(|s| s.ip() == ip && (s.port() == 0 || s.port() == a.port()))
            && self.authorized(&ip.to_string(), a.port())
    }
    fn bind(&self, input: &mut Input<'_>, tcp: bool) -> ResultIo<Socket> {
        let (host, port) = endpoint(input)?;
        let ip = host.parse::<IpAddr>().map_err(|_| bad())?;
        let family = case(input)?.0;
        let addr = SocketAddr::new(ip, port);
        if !compatible(ip, family)
            || family == 2 && !ip.is_ipv6()
            || !self.policy.bindings.contains(&addr)
            || port == 0 && !self.policy.ephemeral
            || !self.authorized(&host, port)
        {
            return Err(denied());
        }
        let socket = Socket::new(
            Domain::for_address(addr),
            if tcp { Type::STREAM } else { Type::DGRAM },
            None,
        )?;
        if ip.is_ipv6() {
            socket.set_only_v6(family != 2)?;
            if socket.only_v6()? != (family != 2) {
                return Err(unsupported());
            }
        }
        socket.set_nonblocking(true)?;
        socket.bind(&addr.into())?;
        let actual = socket.local_addr()?.as_socket().ok_or_else(bad)?;
        if actual.ip() != ip
            || actual.port() == 0
            || !self.authorized(&ip.to_string(), actual.port())
        {
            return Err(denied());
        }
        Ok(socket)
    }
}
pub(super) fn deadline(input: &mut Input<'_>) -> ResultIo<Instant> {
    let ms = number(input)?;
    if ms > 60000 {
        return Err(bad());
    }
    Ok(Instant::now() + Duration::from_millis(ms))
}
pub(super) fn wait<T>(
    end: Instant,
    stop: &impl Fn() -> bool,
    mut action: impl FnMut() -> ResultIo<T>,
) -> ResultIo<Option<T>> {
    loop {
        if stop() {
            return Err(closed());
        }
        match action() {
            Ok(v) => return Ok(Some(v)),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e),
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(left.min(Duration::from_millis(3)))
    }
}
struct Packet {
    socket: UdpSocket,
    pending: Option<(Vec<u8>, SocketAddr)>,
}
impl Packet {
    fn call(
        &mut self,
        scope: &AccessScope,
        index: usize,
        input: &mut Input<'_>,
        stop: &impl Fn() -> bool,
        out: &mut Output,
    ) -> ResultIo<Option<u64>> {
        let socket = &self.socket;
        match index {
            1 => {
                let a = socket.local_addr()?;
                out.record(|o| put(o, a))
            }
            2 | 3 => {
                let mut f = section(input)?;
                let group = f
                    .string()
                    .ok_or_else(bad)?
                    .parse::<IpAddr>()
                    .map_err(|_| bad())?;
                let adapter = f.string().ok_or_else(bad)?;
                let (_, _, iface) = scope
                    .policy
                    .multicast
                    .iter()
                    .find(|(ip, key, _)| *ip == group && key == &adapter)
                    .ok_or_else(denied)?;
                if !group.is_multicast()
                    || !scope.authorized(&group.to_string(), socket.local_addr()?.port())
                {
                    return Err(denied());
                }
                match group {
                    IpAddr::V4(g) => {
                        let local = std::net::Ipv4Addr::from(*iface);
                        if index == 2 {
                            socket.join_multicast_v4(&g, &local)?
                        } else {
                            socket.leave_multicast_v4(&g, &local)?
                        }
                    }
                    IpAddr::V6(g) => {
                        if index == 2 {
                            socket.join_multicast_v6(&g, *iface)?
                        } else {
                            socket.leave_multicast_v6(&g, *iface)?
                        }
                    }
                }
            }
            4 => {
                let hops = byte(input)?;
                if hops == 0 || hops > scope.policy.hops {
                    return Err(denied());
                }
                let sock = socket2::SockRef::from(socket);
                if socket.local_addr()?.is_ipv4() {
                    sock.set_ttl_v4(hops.into())?;
                    sock.set_multicast_ttl_v4(hops.into())?
                } else {
                    sock.set_unicast_hops_v6(hops.into())?;
                    sock.set_multicast_hops_v6(hops.into())?
                }
            }
            5 => {
                let (host, port) = endpoint(input)?;
                let body = input.bytes().ok_or_else(bad)?;
                let end = deadline(input)?;
                let family = if !socket.local_addr()?.is_ipv6() {
                    0
                } else if socket2::SockRef::from(socket).only_v6()? {
                    1
                } else {
                    2
                };
                let a = *scope
                    .targets(&host, port, family)?
                    .first()
                    .ok_or_else(denied)?;
                if a.ip().is_multicast()
                    && !scope.policy.multicast.iter().any(|(ip, ..)| *ip == a.ip())
                {
                    return Err(denied());
                }
                let wire = match a {
                    SocketAddr::V4(v) if family == 2 => {
                        SocketAddr::new(v.ip().to_ipv6_mapped().into(), v.port())
                    }
                    _ => a,
                };
                let n = wait(end, stop, || socket.send_to(&body, wire))?.ok_or_else(late)?;
                if n != body.len() {
                    return Err(io::ErrorKind::WriteZero.into());
                }
            }
            6 => {
                let cap = capacity(input)?;
                let end = deadline(input)?;
                if self.pending.is_none() {
                    let mut b = vec![0u8; 65536];
                    if let Some((n, a)) = wait(end, stop, || socket.recv_from(&mut b))? {
                        if !scope.source(a) {
                            return Err(denied());
                        }
                        b.truncate(n);
                        self.pending = Some((b, a));
                    }
                }
                out.option(&self.pending, |o, (b, a)| {
                    o.record(|o| {
                        o.record(|o| put(o, *a));
                        o.bytes(&b[..b.len().min(cap)]);
                        system::choice(o, u32::from(b.len() > cap))
                    })
                });
                return Ok(self.pending.as_ref().map(|_| 1));
            }
            _ => return Err(bad()),
        }
        Ok(None)
    }
}
fn capacity(input: &mut Input<'_>) -> ResultIo<usize> {
    let v = number(input)?;
    if !(1..=4194304).contains(&v) {
        return Err(bad());
    }
    Ok(v as usize)
}

enum Pipe {
    Raw(TcpStream),
    Tls(Box<native_tls::TlsStream<TcpStream>>),
}
struct Stream {
    pipe: Pipe,
    buffer: std::collections::VecDeque<u8>,
    rx: bool,
    tx: bool,
}
impl Stream {
    fn new(pipe: Pipe) -> Self {
        Self {
            pipe,
            buffer: Default::default(),
            rx: true,
            tx: true,
        }
    }
    fn socket(&self) -> &TcpStream {
        match &self.pipe {
            Pipe::Raw(s) => s,
            Pipe::Tls(s) => s.get_ref(),
        }
    }
    fn call(
        &mut self,
        index: usize,
        input: &mut Input<'_>,
        stop: &impl Fn() -> bool,
        out: &mut Output,
    ) -> ResultIo<Option<u64>> {
        match index {
            1 | 2 => {
                let a = if index == 1 {
                    self.socket().local_addr()?
                } else {
                    self.socket().peer_addr()?
                };
                out.record(|o| put(o, a))
            }
            3 => self.socket().set_nodelay(byte(input)? != 0)?,
            4 => {
                let cap = capacity(input)?;
                let end = deadline(input)?;
                if self.rx && self.buffer.is_empty() {
                    let mut b = vec![0; cap.min(65536)];
                    match wait(end, stop, || match &mut self.pipe {
                        Pipe::Raw(s) => s.read(&mut b),
                        Pipe::Tls(s) => s.read(&mut b),
                    })? {
                        Some(0) => self.rx = false,
                        Some(n) => self.buffer.extend(&b[..n]),
                        None => {
                            system::choice(out, 1);
                            return Ok(None);
                        }
                    }
                }
                if self.buffer.is_empty() {
                    system::choice(out, 2)
                } else {
                    let n = cap.min(self.buffer.len());
                    out.u32(0).record(|o| {
                        o.bytes(&self.buffer.make_contiguous()[..n]);
                    });
                    return Ok(Some(n as u64));
                }
            }
            5 => {
                let b = input.bytes().ok_or_else(bad)?;
                let end = deadline(input)?;
                if !self.tx {
                    return Err(io::ErrorKind::BrokenPipe.into());
                }
                if b.len() > 4194304 {
                    return Err(bad());
                }
                let n = if b.is_empty() {
                    0
                } else {
                    let n = wait(end, stop, || match &mut self.pipe {
                        Pipe::Raw(s) => s.write(&b),
                        Pipe::Tls(s) => s.write(&b),
                    })?
                    .ok_or_else(late)?;
                    if n == 0 {
                        return Err(io::ErrorKind::WriteZero.into());
                    }
                    n
                };
                out.i64(n as u64);
            }
            6 => {
                let side = case(input)?.0;
                let Pipe::Raw(s) = &self.pipe else {
                    return Err(unsupported());
                };
                s.shutdown(match side {
                    0 => Shutdown::Read,
                    1 => Shutdown::Write,
                    2 => Shutdown::Both,
                    _ => return Err(bad()),
                })?;
                if side != 1 {
                    self.rx = false;
                    self.buffer.clear()
                }
                if side != 0 {
                    self.tx = false
                }
            }
            _ => return Err(bad()),
        }
        Ok(None)
    }
}
fn dial(addr: SocketAddr, end: Instant, stop: &impl Fn() -> bool) -> ResultIo<TcpStream> {
    if end <= Instant::now() {
        return Err(late());
    }
    let socket = Socket::new(Domain::for_address(addr), Type::STREAM, None)?;
    socket.set_nonblocking(true)?;
    if stop() {
        return Err(closed());
    }
    match socket.connect(&addr.into()) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.raw_os_error() == Some(115) => {
            wait(end, stop, || {
                if let Some(e) = socket.take_error()? {
                    return Err(e);
                }
                match socket.peer_addr() {
                    Ok(_) => Ok(()),
                    Err(e) if e.kind() == io::ErrorKind::NotConnected => {
                        Err(io::ErrorKind::WouldBlock.into())
                    }
                    Err(e) => Err(e),
                }
            })?
            .ok_or_else(late)?;
        }
        Err(e) => return Err(e),
    }
    let socket: TcpStream = socket.into();
    if socket.peer_addr()? != addr {
        return Err(denied());
    }
    Ok(socket)
}
fn tls(
    socket: TcpStream,
    name: &str,
    end: Instant,
    stop: &impl Fn() -> bool,
    roots: &[native_tls::Certificate],
) -> ResultIo<Pipe> {
    let mut builder = native_tls::TlsConnector::builder();
    for root in roots {
        builder.add_root_certificate(root.clone());
    }
    let connector = builder.build().map_err(|_| unsupported())?;
    handshake(connector.connect(name, socket), end, stop)
}
fn handshake(
    mut result: Result<native_tls::TlsStream<TcpStream>, native_tls::HandshakeError<TcpStream>>,
    end: Instant,
    stop: &impl Fn() -> bool,
) -> ResultIo<Pipe> {
    loop {
        match result {
            Ok(t) => return Ok(Pipe::Tls(Box::new(t))),
            Err(native_tls::HandshakeError::Failure(_)) => {
                return Err(io::ErrorKind::InvalidData.into())
            }
            Err(native_tls::HandshakeError::WouldBlock(pending)) => {
                if stop() {
                    return Err(closed());
                }
                if Instant::now() >= end {
                    return Err(late());
                }
                std::thread::sleep(Duration::from_millis(2));
                result = pending.handshake();
            }
        }
    }
}

#[derive(Default)]
pub(in crate::runtime::v5::allowed) struct Tickets(Mutex<std::collections::HashMap<i64, Ticket>>);
struct Ticket {
    owner: i64,
    provider: StrandId,
    listener: Arc<Gate>,
    socket: TcpStream,
    issued: bool,
}
struct Listener {
    socket: TcpListener,
    owner: i64,
    tickets: Arc<Tickets>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.tickets
            .0
            .lock()
            .unwrap()
            .retain(|_, t| t.owner != self.owner)
    }
}
pub(super) fn serial() -> i64 {
    static NEXT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
impl Listener {
    fn call(
        &self,
        ctx: &Context,
        index: usize,
        input: &mut Input<'_>,
        stop: &impl Fn() -> bool,
        out: &mut Output,
    ) -> ResultIo<Option<u64>> {
        match index {
            1 => {
                let a = self.socket.local_addr()?;
                out.record(|o| put(o, a))
            }
            2 => {
                let provider = ctx
                    .paired
                    .as_ref()
                    .filter(|s| s.gate.open())
                    .ok_or_else(denied)?;
                let end = deadline(input)?;
                let Some((socket, a)) = wait(end, stop, || self.socket.accept())? else {
                    out.0.push(0);
                    return Ok(None);
                };
                if !ctx.scope.source(a) {
                    return Err(denied());
                }
                socket.set_nonblocking(true)?;
                let mut tickets = self.tickets.0.lock().unwrap();
                if tickets.len() >= 64 {
                    return Err(io::ErrorKind::ResourceBusy.into());
                }
                let n = serial();
                tickets.insert(
                    n,
                    Ticket {
                        owner: self.owner,
                        provider: provider.id,
                        listener: ctx.site.gate.clone(),
                        socket,
                        issued: false,
                    },
                );
                out.0.push(1);
                out.i64(n as u64);
                return Ok(Some(n as u64));
            }
            3 => {
                let id = input.i64().ok_or_else(bad)?;
                let mut tickets = self.tickets.0.lock().unwrap();
                if tickets.get(&id).is_some_and(|t| t.owner == self.owner) {
                    tickets.remove(&id);
                }
                out.0.clear();
            }
            _ => return Err(bad()),
        }
        Ok(None)
    }
}
struct Context {
    site: Arc<Site>,
    scope: AccessScope,
    paired: Option<Arc<Site>>,
    tickets: Arc<Tickets>,
}
enum State {
    Server(Box<server::Exchange>),
    Listener(Listener),
    Stream(Stream),
    Packet(Packet),
}
pub(in crate::runtime::v5::allowed) struct Transport {
    state: State,
    permit: Arc<net::Permit>,
}
impl Transport {
    pub(in crate::runtime::v5::allowed) fn release_unissued(&self) {
        if let State::Listener(l) = &self.state {
            l.tickets
                .0
                .lock()
                .unwrap()
                .retain(|_, t| t.owner != l.owner || t.issued);
        }
    }
    pub(in crate::runtime::v5::allowed) fn accept(&mut self, n: u64) {
        match &mut self.state {
            State::Server(s) => s.accept(),
            State::Stream(s) => {
                s.buffer.drain(..n as usize);
            }
            State::Packet(p) => {
                p.pending.take();
            }
            State::Listener(l) => {
                if let Some(t) = l.tickets.0.lock().unwrap().get_mut(&(n as i64)) {
                    t.issued = true
                }
            }
        }
    }
}
impl Context {
    fn tunnel(
        &self,
        key: &str,
        dest: SocketAddr,
        end: Instant,
        stop: &impl Fn() -> bool,
    ) -> ResultIo<TcpStream> {
        let (_, addr) = self
            .scope
            .policy
            .proxies
            .iter()
            .find(|(name, _)| name == key)
            .ok_or_else(denied)?;
        if !compatible(addr.ip(), 2) || !self.scope.authorized(&addr.ip().to_string(), addr.port())
        {
            return Err(denied());
        }
        let mut s = dial(*addr, end, stop)?;
        // Pin the final address. No host credentials, redirects, or implicit retry.
        let request = format!("CONNECT {dest} HTTP/1.1\r\nHost: {dest}\r\n\r\n");
        let mut data = request.as_bytes();
        while !data.is_empty() {
            let n = wait(end, stop, || s.write(data))?.ok_or_else(late)?;
            if n == 0 {
                return Err(closed());
            }
            data = &data[n..]
        }
        let mut header = vec![];
        while !header.ends_with(b"\r\n\r\n") {
            if header.len() >= 8192 {
                return Err(bad());
            }
            let mut b = [0];
            if wait(end, stop, || s.read(&mut b))?.ok_or_else(late)? == 0 {
                return Err(closed());
            }
            header.push(b[0]);
        }
        if !header.starts_with(b"HTTP/1.1 200 ") && !header.starts_with(b"HTTP/1.0 200 ") {
            return Err(denied());
        }
        Ok(s)
    }
}
impl Context {
    fn open(
        &self,
        contract: Contract,
        input: &mut Input<'_>,
        stop: &impl Fn() -> bool,
    ) -> ResultIo<State> {
        match contract {
            Contract::Server => Ok(State::Server(Box::new(server::Exchange::open(
                &self.scope,
                input,
                stop,
            )?))),
            Contract::Listener => {
                let socket = self.scope.bind(input, true)?;
                let backlog = number(input)?;
                if !(1..=1024).contains(&backlog) {
                    return Err(bad());
                }
                socket.listen(backlog as i32)?;
                Ok(State::Listener(Listener {
                    socket: socket.into(),
                    owner: serial(),
                    tickets: self.tickets.clone(),
                }))
            }
            Contract::Udp => Ok(State::Packet(Packet {
                socket: self.scope.bind(input, false)?.into(),
                pending: None,
            })),
            Contract::Tcp => {
                let (kind, mut fields) = case(input)?;
                let pipe = if kind == 1 {
                    let n = fields.i64().ok_or_else(bad)?;
                    let mut tickets = self.tickets.0.lock().unwrap();
                    let t = tickets.get(&n).ok_or_else(denied)?;
                    if self.scope.policy.require_tls
                        || t.provider != self.site.id
                        || !t.issued
                        || !t.listener.open()
                        || !self.scope.source(t.socket.peer_addr()?)
                    {
                        return Err(denied());
                    }
                    Pipe::Raw(tickets.remove(&n).unwrap().socket)
                } else {
                    let (host, port) = endpoint(&mut fields)?;
                    let family = case(&mut fields)?.0;
                    let mut route = section(&mut fields)?;
                    let proxy = route.option().ok_or_else(bad)?;
                    let secure = byte(&mut route)? != 0;
                    if !secure && self.scope.policy.require_tls
                        || proxy.is_none() && self.scope.policy.require_proxy
                    {
                        return Err(denied());
                    }
                    let end = deadline(&mut fields)?;
                    let dest = *self
                        .scope
                        .targets(&host, port, family)?
                        .first()
                        .ok_or_else(denied)?;
                    let socket = if let Some(name) = proxy {
                        self.tunnel(&name, dest, end, stop)?
                    } else {
                        dial(dest, end, stop)?
                    };
                    if secure {
                        tls(socket, &host, end, stop, &self.scope.policy.roots)?
                    } else {
                        Pipe::Raw(socket)
                    }
                };
                Ok(State::Stream(Stream::new(pipe)))
            }
            _ => Err(bad()),
        }
    }
}

fn operation(contract: Contract, index: usize) -> &'static str {
    match contract {
        Contract::Server => [
            "net.server.open",
            "net.server.request",
            "net.server.begin",
            "net.server.chunk",
            "net.server.finish",
            "net.server.upgrade",
            "net.server.next",
            "net.server.send",
            "net.server.close",
        ][index],
        Contract::Resolver => ["net.resolver.resolve"][index],
        Contract::Tcp => [
            "net.tcp.open",
            "net.tcp.local_address",
            "net.tcp.peer_address",
            "net.tcp.set_nodelay",
            "net.tcp.read",
            "net.tcp.write",
            "net.tcp.shutdown",
            "net.tcp.close",
        ][index],
        Contract::Udp => [
            "net.udp.open",
            "net.udp.local_address",
            "net.udp.join",
            "net.udp.leave",
            "net.udp.set_hops",
            "net.udp.send",
            "net.udp.receive",
            "net.udp.close",
        ][index],
        Contract::Listener => [
            "net.listener.open",
            "net.listener.local_address",
            "net.listener.accept",
            "net.listener.discard",
            "net.listener.close",
        ][index],
        _ => unreachable!(),
    }
}
fn resolve(scope: &AccessScope, input: &mut Input<'_>) -> ResultIo<Vec<u8>> {
    let (host, port) = endpoint(input)?;
    let family = case(input)?.0;
    deadline(input)?;
    let rows = scope.targets(&host, port, family)?;
    let mut out = Output(vec![0]);
    out.list(&rows, |o, a| put(o, *a));
    Ok(out.0)
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn endpoint(
        &mut self,
        site: Arc<Site>,
        contract: Contract,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Endpoint(_, policy, owner) = &site.what else {
            return Err("invalid network grant".into());
        };
        if *owner.get_or_init(|| self.vm.id) != self.vm.id {
            return Err("the network interface has to be granted again".into());
        }
        let op = operation(contract, member);
        let data = contract.abi().1.encode(input, mem)?;
        let (permit, host, paired) = {
            let st = self.vm.st();
            let paired = policy.tcp_key.as_ref().and_then(|key| {
                let strand = st.strands.get(&self.vm.id)?;
                let g = st.allowed.find(&strand.name, key)?;
                if g.site.what.kind() != Kind::Tcp || Self::bound(strand, key) != Some(g.site.id) {
                    return None;
                }
                Some(g.site.clone())
            });
            (st.outbound.enter(), st.net_allow.clone(), paired)
        };
        let Some(permit) = permit else {
            return Ok(Reply::Cancelled);
        };
        let scope = AccessScope {
            policy: policy.clone(),
            manifest: self.vm.spec.info.nets.clone(),
            host,
        };
        let ctx = Context {
            site: site.clone(),
            scope,
            paired,
            tickets: self.readers.1.clone(),
        };
        if contract == Contract::Resolver {
            let Some(turn) = self.turn(&site).await else {
                return Ok(Reply::Cancelled);
            };
            let data = resolve(&ctx.scope, &mut Input::new(&data))
                .unwrap_or_else(|e| problem(op, e, None, None));
            if permit.revoked() || self.interrupted() || !turn.accepts(self.undo) {
                return Ok(Reply::Cancelled);
            }
            self.native_delivery = Some(turn);
            return Ok(Reply::Done(data));
        }
        if member == 0 {
            let Some(seat) = site.gate.readers.reserve(self.vm.resource_owner()) else {
                return Ok(failure(op, 5, None));
            };
            let Some(turn) = self.turn(&site).await else {
                return Ok(Reply::Cancelled);
            };
            let work = net::io().spawn_blocking(move || {
                let stop = || turn.stop.stopped() || permit.revoked();
                if stop() {
                    return Err(closed());
                }
                let state = ctx.open(contract, &mut Input::new(&data), &stop)?;
                Ok(OpenFile {
                    file: Device::Network(Box::new(Transport { state, permit })),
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
        let id = Input::new(&data).i64().ok_or("missing network number")?;
        let found = site
            .gate
            .readers
            .find(self.vm.resource_owner(), site.id, id)
            .filter(|h| h.belongs(&self.readers.0));
        if (contract == Contract::Server && member == 8)
            || (member == 7 && contract != Contract::Server)
            || contract == Contract::Listener && member == 4
        {
            if let Some(h) = found {
                h.close()
            }
            return Ok(Reply::Done(vec![]));
        }
        let discard = contract == Contract::Listener && member == 3;
        let reject = |kind| {
            if discard {
                Reply::Done(vec![])
            } else {
                failure(op, kind, None)
            }
        };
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
            let Device::Network(t) = &mut loan.held.as_mut().unwrap().file else {
                unreachable!()
            };
            let stop = || turn.stop.stopped() || loan.handle.closed() || t.permit.revoked();
            if stop() {
                return None;
            }
            let mut input = Input::new(&data[8..]);
            let mut out = Output(vec![0]);
            let result = match &mut t.state {
                State::Server(s) => s.call(&ctx.scope, member, &mut input, &stop, &mut out),
                State::Packet(s) => s.call(&ctx.scope, member, &mut input, &stop, &mut out),
                State::Stream(s) => s.call(member, &mut input, &stop, &mut out),
                State::Listener(s) => s.call(&ctx, member, &mut input, &stop, &mut out),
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
        if permit.revoked() || turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted()
        {
            return Ok(Reply::Cancelled);
        }
        self.delivery = Some(Delivery(Some(Pending::Borrow(loan, next))));
        Ok(Reply::Done(reply))
    }
}
