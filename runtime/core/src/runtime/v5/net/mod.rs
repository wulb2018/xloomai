//! N1、N3。未绑定到普通提供方的 Http@1、Live@1、Socket@1 由宿主处理。镜像和宿主各自授权，取交集。
use super::*;
use reqwest::{header, Method, Url};
mod dial;
mod gateway;
mod line;
mod live;
mod outbound;
mod secret;
mod socket;
mod wire;
pub(in crate::runtime) use gateway::Gateway;
pub use gateway::Listening;
use line::{Connection, Kind, Line, CONNECTIONS};
pub(super) use line::{Lines, Receipt};
pub(in crate::runtime) use outbound::Outbound;
pub(super) use outbound::Permit;
pub(in crate::runtime) use secret::Policy;
pub(super) use socket::sha1 as websocket_accept;

pub(in crate::runtime) fn connection_counts(instance: &Arc<Mutex<Inner>>) -> ConnectionCounts {
    CONNECTIONS.counts(instance)
}

type Headers = Vec<(String, String)>;
const HTTP: &str = "std.net.Http";
const LIMIT: usize = 16 << 20;
const METHODS: [Method; 6] = [
    Method::GET,
    Method::HEAD,
    Method::POST,
    Method::PUT,
    Method::PATCH,
    Method::DELETE,
];
struct Request {
    method: Method,
    url: String,
    headers: Headers,
    body: Vec<u8>,
    timeout: Duration,
}
struct Response {
    status: u16,
    headers: Headers,
    body: Vec<u8>,
}
enum Failure {
    Denied(String),
    Bad(String),
    /// 原因给宿主看，应用只得到名字。
    Key {
        name: String,
        reason: String,
    },
    Dns,
    Refused,
    Tls,
    Timeout,
    Closed,
    Large,
    NotRead,
}

pub(super) fn validate(h: &Header, m: &Metadata) -> Result<(), String> {
    let mut ports = h
        .needs
        .iter()
        .map(|n| &n.iface)
        .filter(|i| x_xir::is_net_client(&i.name))
        .chain(
            h.gives
                .iter()
                .map(|g| &g.iface)
                .filter(|i| i.name == x_xir::NET_HANDLER),
        )
        .peekable();
    if ports.peek().is_none() {
        return Ok(());
    }
    let (u, d) = x_xir::check(&m.info.types);
    if !d.is_empty() {
        return Err("invalid network type table".into());
    }
    for i in ports {
        wire::validate(i, &u.types)?
    }
    Ok(())
}
impl Runtime {
    /// 只设置宿主的上界。每次请求仍须通过调用方镜像的授权。
    pub fn allow_net(&mut self, pattern: &str) -> Result<(), String> {
        x_xir::check_net_pattern(pattern)?;
        if self.clock.is_virtual() {
            return Err("offline: the test runtime cannot grant network access".into());
        }
        let mut st = self.st();
        if st.outbound.revoked() {
            return Err("this runtime has revoked network access".into());
        }
        if !st.strands.is_empty() {
            return Err("the network policy must be set before weaving".into());
        }
        st.net_allow.push(pattern.to_owned());
        Ok(())
    }
}
impl Call<'_> {
    /// One explicitly selected service. Reuse the caller's manifest and the
    /// runtime's outbound gate; never follow a redirect with audio content.
    pub(super) async fn voice_upload(
        &mut self,
        url: String,
        rate: i64,
        pcm: Vec<u8>,
        stop: &Stop,
    ) -> std::io::Result<String> {
        use std::io::ErrorKind;
        let permit = self
            .vm
            .st()
            .outbound
            .enter()
            .ok_or(ErrorKind::PermissionDenied)?;
        let allow = granted(&self.vm, &permit);
        let req = Request {
            method: Method::POST,
            url,
            headers: vec![
                ("content-type".into(), "application/octet-stream".into()),
                ("x-pcm-rate".into(), rate.to_string()),
            ],
            body: pcm,
            timeout: Duration::from_secs(30),
        };
        let res = stop
            .until(permit.until(on_io(fetch(req, 2, &allow))))
            .await
            .flatten()
            .ok_or(ErrorKind::Interrupted)?;
        if permit.revoked() {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let response = res.map_err(|e| match e {
            Failure::Denied(_) | Failure::Key { .. } => ErrorKind::PermissionDenied,
            Failure::Timeout => ErrorKind::TimedOut,
            _ => ErrorKind::Other,
        })?;
        if !(200..300).contains(&response.status) || response.body.len() > 65536 {
            return Err(ErrorKind::InvalidData.into());
        }
        String::from_utf8(response.body).map_err(|_| ErrorKind::InvalidData.into())
    }
    /// 这个依赖由宿主提供时，返回接口的名字。
    pub(super) fn builtin_net(&self, port: usize) -> Option<String> {
        let key = self.vm.spec.needs.get(port)?;
        let st = self.vm.st();
        let f = &st.strands[&self.vm.id];
        if f.committed.as_ref()?.contains_key(key) {
            return None;
        }
        let mut needs = f.needs.iter().filter(|n| n.key == *key && !n.optional);
        let need = needs.find(|n| x_xir::is_net_client(&n.iface.name))?;
        Some(need.iface.name.clone())
    }
    pub(super) async fn net(
        &mut self,
        iface: &str,
        member: usize,
        args: usize,
        ret: usize,
        act: bool,
    ) -> Result<u64, String> {
        if self.vm.clock.is_virtual() {
            let why = format!("the test did not bind {iface}");
            return Err(self.vm.clock.offline(why));
        }
        if act || self.vm.spec.info.abi_version != v6::VERSION {
            return Err(format!("invalid call to {iface}"));
        }
        if matches!((iface, member), (x_xir::NET_LIVE | x_xir::NET_SOCKET, 3)) {
            let id = wire::id(args)?;
            let kind = if iface == x_xir::NET_LIVE {
                Kind::Live
            } else {
                Kind::Socket
            };
            if let Some(line) = self.line(kind, id) {
                line.close()
            }
            return Ok(0);
        }
        let permit = self.vm.st().outbound.enter();
        if let Some(permit) = permit {
            let work = self.outgoing(iface, member, args, ret, &permit);
            match permit.until(work).await {
                // 取消线和宿主错误仍走原通道。撤销先于结果提交时不交付旧数据。
                Some(Ok(0)) if permit.revoked() => drop(self.receipt.take()),
                Some(result) => return result,
                None => {}
            }
            return self.refuse(ret, Failure::Closed);
        }
        match (iface, member) {
            (HTTP, 0..=2) | (x_xir::NET_LIVE, 0 | 1) | (x_xir::NET_SOCKET, 0) => {
                let url = wire::request_url(iface == HTTP && member == 0, args)?;
                self.refuse(ret, Failure::Denied(url))
            }
            (x_xir::NET_LIVE, 2) | (x_xir::NET_SOCKET, 1 | 2) => self.refuse(ret, Failure::Closed),
            _ => Err(format!("invalid call to {iface}")),
        }
    }
    async fn outgoing(
        &mut self,
        iface: &str,
        member: usize,
        args: usize,
        ret: usize,
        permit: &Arc<Permit>,
    ) -> Result<u64, String> {
        match (iface, member) {
            (HTTP, 0..=2) => self.http(member, args, ret, permit).await,
            (x_xir::NET_LIVE, 0 | 1) => self.live_open(member == 0, args, ret, permit).await,
            (x_xir::NET_LIVE, 2) => self.live_next(args, ret).await,
            (x_xir::NET_SOCKET, 0) => self.socket_connect(args, ret, permit).await,
            (x_xir::NET_SOCKET, 1) => self.socket_next(args, ret).await,
            (x_xir::NET_SOCKET, 2) => self.socket_send(args, ret).await,
            _ => Err(format!("invalid call to {iface}")),
        }
    }
    async fn http(
        &mut self,
        member: usize,
        args: usize,
        ret: usize,
        permit: &Arc<Permit>,
    ) -> Result<u64, String> {
        let req = wire::request(member, args)?;
        let vm = self.vm.clone();
        let allow = granted(&vm, permit);
        let call = on_io(fetch(req, member, &allow));
        let Some(res) = self.stop.until(call).await else {
            return Ok(1);
        };
        self.report_key(&res);
        wire::result(&self.temp, ret, res)?;
        Ok(0)
    }
    async fn live_open(
        &mut self,
        follow: bool,
        args: usize,
        ret: usize,
        permit: &Arc<Permit>,
    ) -> Result<u64, String> {
        let req = wire::request(1, args)?;
        let Some(seat) = permit.connections().reserve(self.vm.resource_owner()) else {
            return self.refuse(ret, Failure::Large);
        };
        let vm = self.vm.clone();
        let allow = granted(&vm, permit);
        let call = on_io(live::open(req, follow, &allow));
        let Some(res) = self.stop.until(call).await else {
            return Ok(1);
        };
        self.report_key(&res);
        match res {
            Ok((status, headers, flow)) => {
                let Some(line) = seat.publish(&self.lines.0, Connection::Live(flow), || {
                    !permit.revoked() && !self.stop.stopped()
                }) else {
                    return self.refuse(ret, Failure::Closed);
                };
                let id = line.id();
                let receipt = Receipt::opened(line);
                wire::opened(&self.temp, ret, id, status, &headers)?;
                self.receipt = Some(receipt);
            }
            Err(e) => return self.refuse(ret, e),
        }
        Ok(0)
    }
    async fn live_next(&mut self, args: usize, ret: usize) -> Result<u64, String> {
        let line = self.line(Kind::Live, wire::id(args)?);
        let Some((line, Connection::Live(flow))) = line.as_ref().map(|l| (l, &l.value)) else {
            return self.refuse(ret, Failure::Closed);
        };
        let Some(got) = self.stop.until(on_io(flow.next())).await else {
            return Ok(1);
        };
        if line.closed() {
            return self.refuse(ret, Failure::Closed);
        }
        let Some((part, turn)) = got else {
            return Err(self.busy());
        };
        if turn.over() {
            line.finish()
        }
        match part {
            Ok(Some(part)) => {
                wire::part(&self.temp, ret, &part)?;
                self.receipt = Some(Receipt::new(|| turn.put_back(part)));
                Ok(0)
            }
            other => self.last(ret, line, other.err()),
        }
    }
    async fn socket_connect(
        &mut self,
        args: usize,
        ret: usize,
        permit: &Arc<Permit>,
    ) -> Result<u64, String> {
        let req = wire::request(1, args)?;
        let Some(seat) = permit.connections().reserve(self.vm.resource_owner()) else {
            return self.refuse(ret, Failure::Large);
        };
        let vm = self.vm.clone();
        let allow = granted(&vm, permit);
        let call = on_io(socket::connect(req, &allow, seat.on_finish()));
        let Some(res) = self.stop.until(call).await else {
            return Ok(1);
        };
        self.report_key(&res);
        match res {
            Ok(socket) => {
                let Some(line) = seat.publish(&self.lines.0, Connection::Socket(socket), || {
                    !permit.revoked() && !self.stop.stopped()
                }) else {
                    return self.refuse(ret, Failure::Closed);
                };
                let id = line.id();
                let receipt = Receipt::opened(line);
                wire::plain(ret, id)?;
                self.receipt = Some(receipt);
            }
            Err(e) => return self.refuse(ret, e),
        }
        Ok(0)
    }
    async fn socket_next(&mut self, args: usize, ret: usize) -> Result<u64, String> {
        let line = self.line(Kind::Socket, wire::id(args)?);
        let Some((line, Connection::Socket(socket))) = line.as_ref().map(|l| (l, &l.value)) else {
            return self.refuse(ret, Failure::Closed);
        };
        let Some(got) = self.stop.until(socket.next()).await else {
            return Ok(1);
        };
        if line.closed() {
            return self.refuse(ret, Failure::Closed);
        }
        let Some((message, turn)) = got else {
            return Err(self.busy());
        };
        match message {
            Ok(Some(message)) => {
                wire::message(&self.temp, ret, &message)?;
                self.receipt = Some(Receipt::new(|| turn.put_back(message)));
                Ok(0)
            }
            other => self.last(ret, line, other.err()),
        }
    }
    async fn socket_send(&mut self, args: usize, ret: usize) -> Result<u64, String> {
        let (id, message) = wire::outgoing(args)?;
        let line = self.line(Kind::Socket, id);
        let Some(Connection::Socket(socket)) = line.as_ref().map(|l| &l.value) else {
            return self.refuse(ret, Failure::Closed);
        };
        match self.stop.until(socket.send(message)).await {
            None => return Ok(1),
            Some(Err(e)) => return self.refuse(ret, e),
            Some(Ok(())) => wire::plain(ret, 0)?,
        }
        Ok(0)
    }
    fn line(&self, kind: Kind, id: i64) -> Option<Arc<Line>> {
        let grant = self.vm.st().outbound.clone();
        grant.connections.find(self.vm.resource_owner(), kind, id)
    }
    fn refuse(&self, ret: usize, e: Failure) -> Result<u64, String> {
        wire::refuse(&self.temp, ret, e)?;
        Ok(0)
    }
    /// `next` 没有等到内容：出错了，或者收完了。等的时候被关掉的算 `closed`。
    fn last(&self, ret: usize, line: &Line, e: Option<Failure>) -> Result<u64, String> {
        match e {
            _ if line.closed() => self.refuse(ret, Failure::Closed),
            Some(e) => self.refuse(ret, e),
            None => wire::plain(ret, 0).map(|()| 0),
        }
    }
    /// 第二个 `next`，断线。
    fn busy(&self) -> String {
        let why =
            "another `next` is already waiting on this connection; only one can wait at a time";
        self.vm.fault(why.into());
        why.into()
    }
    /// 不能用 key 的原因告诉宿主。
    fn report_key<T>(&self, res: &Result<T, Failure>) {
        if let Err(Failure::Key { name: key, reason }) = res {
            let mut st = self.vm.st();
            let name = st.name(self.vm.id);
            st.events.push(Event::KeyRefused {
                id: self.vm.id,
                name,
                key: key.clone(),
                reason: reason.clone(),
            });
        }
    }
}

fn granted<'a>(vm: &'a Vm, permit: &'a Arc<Permit>) -> Allowed<'a> {
    let st = vm.st();
    let keys = &vm.spec.info.keys;
    Allowed {
        permit,
        manifest: &vm.spec.info.nets,
        policy: st.net_allow.clone(),
        keys: st.keys.access(&st.name(vm.id), keys),
    }
}

pub(super) fn io() -> &'static tokio::runtime::Runtime {
    static IO: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    IO.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_io()
            .enable_time()
            .worker_threads(2)
            .thread_stack_size(x_execution::stack())
            .thread_name("x-io")
            .build()
            .expect("cannot start the network scheduler")
    })
}
pub(super) fn allowed(patterns: &[String], url: &Url, host: &str) -> bool {
    patterns.iter().any(|pat| {
        if pat == "*" {
            return true;
        }
        let name = match pat.rsplit_once(':') {
            Some((n, p)) if !p.contains(']') => {
                if p.parse::<u16>().ok() != url.port_or_known_default() {
                    return false;
                }
                n
            }
            _ => pat.as_str(),
        };
        if let Some(suffix) = name.strip_prefix("*.") {
            url.domain().is_some()
                && host.len() > suffix.len() + 1
                && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
                && host[host.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
        } else if url.domain().is_none() {
            host == name
        } else {
            host.eq_ignore_ascii_case(name)
        }
    })
}
// URL 解析会折叠 IPv6 零段、改写 IPv4 简写。IP 授权按原文比较（net.md 3）。
// 相对重定向没有新 authority，沿用上一跳的原文。每次仍独立检查端口。
fn check(
    url: &Url,
    raw: &str,
    previous: Option<(&Url, &str)>,
    allow: &Allowed<'_>,
) -> Result<String, Failure> {
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Failure::Bad(
            "expected an HTTP or HTTPS address without user information".into(),
        ));
    }
    let bad = || Failure::Bad("invalid HTTP address".into());
    if raw.trim() != raw || raw.chars().any(char::is_control) || raw.contains('\\') {
        return Err(bad());
    }
    let authority = raw.strip_prefix("//").or_else(|| {
        let (scheme, rest) = raw.split_once("://")?;
        scheme.eq_ignore_ascii_case(url.scheme()).then_some(rest)
    });
    let host = if let Some(rest) = authority {
        let raw_host = rest
            .split(['/', '?', '#'])
            .next()
            .filter(|h| !h.is_empty() && !h.contains('@'))
            .ok_or_else(bad)?;
        if let Some(domain) = url.domain() {
            domain.to_owned()
        } else {
            let authority = raw_host
                .parse::<hyper::http::uri::Authority>()
                .map_err(|_| bad())?;
            authority.host().to_owned()
        }
    } else {
        let (base, host) = previous.ok_or_else(bad)?;
        if base.origin() != url.origin() {
            return Err(bad());
        }
        host.to_owned()
    };
    if !allowed(allow.manifest, url, &host) || !allowed(&allow.policy, url, &host) {
        return Err(Failure::Denied(url.to_string()));
    }
    Ok(host)
}
fn valid_header(name: &str) -> bool {
    !matches!(
        name.to_ascii_lowercase().as_str(),
        "host"
            | "content-length"
            | "transfer-encoding"
            | "connection"
            | "upgrade"
            | "proxy-authorization"
            | "proxy-connection"
            | "keep-alive"
            | "te"
            | "trailer"
    )
}
/// 一次请求能连哪里、能用哪些 key。
struct Allowed<'a> {
    permit: &'a Arc<Permit>,
    manifest: &'a [String],
    policy: Vec<String>,
    keys: secret::Access<'a>,
}

/// 检查过的地址，和填好 key 的头部。
struct Admitted {
    url: Url,
    /// 主机的原文，见 `check`。
    host: String,
    filled: secret::Filled,
}

impl Allowed<'_> {
    async fn admit(
        &self,
        raw: &str,
        headers: Headers,
        limit: Duration,
    ) -> Result<Admitted, Failure> {
        let url = Url::parse(raw).map_err(|e| Failure::Bad(e.to_string()))?;
        let host = check(&url, raw, None, self).map_err(|e| {
            if matches!(e, Failure::Denied(_)) {
                Failure::Denied(raw.to_owned())
            } else {
                e
            }
        })?;
        if limit.is_zero() {
            return Err(Failure::Timeout);
        }
        self.permit.check()?;
        let filled = tokio::time::timeout(limit, self.keys.fill(headers, &url, &host, self.permit));
        let filled = filled.await.map_err(|_| Failure::Timeout)??;
        self.permit.check()?;
        Ok(Admitted { url, host, filled })
    }
    /// 要跟随时返回下一跳的地址和主机。
    fn redirect(
        &self,
        status: u16,
        headers: &header::HeaderMap,
        url: &Url,
        host: &str,
    ) -> Result<Option<(Url, String)>, Failure> {
        self.permit.check()?;
        let location = headers.get(header::LOCATION);
        let Some(location) = location.filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308))
        else {
            return Ok(None);
        };
        let raw = location
            .to_str()
            .map_err(|_| Failure::Bad("invalid redirect address".into()))?;
        let next = url.join(raw).map_err(|e| Failure::Bad(e.to_string()))?;
        let host = check(&next, raw, Some((url, host)), self)?;
        Ok(Some((next, host)))
    }
}

/// 在网络线程的环境里等。X 调度器持有 Future，取消时直接丢弃，网络线程不持有调用帧。
async fn on_io<T>(work: impl std::future::Future<Output = T>) -> T {
    let mut work = std::pin::pin!(work);
    std::future::poll_fn(|cx| {
        let _entered = io().enter();
        work.as_mut().poll(cx)
    })
    .await
}

fn listed(headers: &header::HeaderMap) -> Headers {
    let text = |v: &header::HeaderValue| String::from_utf8_lossy(v.as_bytes()).into_owned();
    let pair = |(k, v): (&header::HeaderName, _)| (k.as_str().to_owned(), text(v));
    headers.iter().map(pair).collect()
}

async fn fetch(mut req: Request, member: usize, allow: &Allowed<'_>) -> Result<Response, Failure> {
    if member == 1 && !matches!(req.method, Method::GET | Method::HEAD) {
        return Err(Failure::NotRead);
    }
    let end = tokio::time::Instant::now() + req.timeout;
    let headers = std::mem::take(&mut req.headers);
    let Admitted { url, host, filled } = allow.admit(&req.url, headers, req.timeout).await?;
    let sent = collect(req, filled.headers, url, host, member != 2, allow);
    let sent = tokio::time::timeout_at(end, sent).await;
    let mut res = sent.unwrap_or(Err(Failure::Timeout));
    secret::mask(&mut res, &filled.secrets);
    res
}
/// 与 Live 共用可中止的连接任务，短请求仍受总时限和正文上限约束。
async fn collect(
    req: Request,
    headers: Vec<(String, header::HeaderValue)>,
    url: Url,
    host: String,
    follow: bool,
    allow: &Allowed<'_>,
) -> Result<Response, Failure> {
    use http_body_util::BodyExt;
    use hyper::body::Body;
    let (mut response, mut body, _job) = live::send(req, follow, url, host, headers, allow).await?;
    if body.size_hint().lower() > LIMIT as u64 {
        return Err(Failure::Large);
    }
    while let Some(frame) = body.frame().await {
        allow.permit.check()?;
        let Ok(chunk) = frame.map_err(|_| Failure::Closed)?.into_data() else {
            continue;
        };
        if chunk.len() > LIMIT - response.body.len() {
            return Err(Failure::Large);
        }
        response.body.extend_from_slice(&chunk);
    }
    Ok(response)
}
