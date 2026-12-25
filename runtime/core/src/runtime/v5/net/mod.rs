//! N1、N3。未绑定到普通提供方的 Http@1、Live@1、Socket@1 由宿主处理。镜像和宿主各自授权，取交集。
use super::*;
use reqwest::{header, Method, Url};
mod dial;
mod gateway;
mod line;
mod live;
mod secret;
mod socket;
mod wire;
pub(in crate::runtime) use gateway::Gateway;
pub use gateway::Listening;
use line::{vacate, Kind, Line, Owner, Resource, Seat};
pub(super) use line::{Lines, Receipt};
pub(in crate::runtime) use secret::Policy;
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
        return Err("网络类型表无效".into());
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
            return Err("offline：测试运行时不能授权网络".into());
        }
        let mut st = self.st();
        if !st.strands.is_empty() {
            return Err("网络策略须在织入前设置".into());
        }
        st.net_allow.push(pattern.to_owned());
        Ok(())
    }
}
impl Call<'_> {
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
            return Err(format!("offline：测试未绑定 {iface}"));
        }
        if act || self.vm.spec.info.abi_version != v6::VERSION {
            return Err(format!("无效的 {iface} 调用"));
        }
        match (iface, member) {
            (HTTP, 0..=2) => self.http(member, args, ret).await,
            (x_xir::NET_LIVE, 0 | 1) => self.live_open(member == 0, args, ret).await,
            (x_xir::NET_LIVE, 2) => self.live_next(args, ret).await,
            (x_xir::NET_SOCKET, 0) => self.socket_connect(args, ret).await,
            (x_xir::NET_SOCKET, 1) => self.socket_next(args, ret).await,
            (x_xir::NET_SOCKET, 2) => self.socket_send(args, ret).await,
            (x_xir::NET_LIVE | x_xir::NET_SOCKET, 3) => {
                let id = wire::id(args)?;
                let resource = if iface == x_xir::NET_LIVE {
                    Resource::Live(id)
                } else {
                    Resource::Socket(id)
                };
                if let Some(line) = self.line(resource) {
                    line.close()
                }
                Ok(0)
            }
            _ => Err(format!("无效的 {iface} 调用")),
        }
    }
    async fn http(&mut self, member: usize, args: usize, ret: usize) -> Result<u64, String> {
        let req = wire::request(member, args)?;
        let vm = self.vm.clone();
        let allow = granted(&vm);
        let call = on_io(fetch(req, member, &allow));
        let Some(res) = self.stop.until(call).await else {
            return Ok(1);
        };
        self.report_key(&res);
        wire::result(&self.temp, ret, res)?;
        Ok(0)
    }
    async fn live_open(&mut self, follow: bool, args: usize, ret: usize) -> Result<u64, String> {
        let req = wire::request(1, args)?;
        let Some(seat) = Seat::take(Owner::of(&self.vm)) else {
            return self.refuse(ret, Failure::Large);
        };
        let vm = self.vm.clone();
        let allow = granted(&vm);
        let call = on_io(live::open(req, follow, &allow));
        let Some(res) = self.stop.until(call).await else {
            return Ok(1);
        };
        self.report_key(&res);
        match res {
            Ok((status, headers, flow)) => {
                let id = self.lines.add(seat, Kind::Live(flow));
                wire::opened(&self.temp, ret, id, status, &headers)?
            }
            Err(e) => return self.refuse(ret, e),
        }
        Ok(0)
    }
    async fn live_next(&mut self, args: usize, ret: usize) -> Result<u64, String> {
        let line = self.line(Resource::Live(wire::id(args)?));
        let Some((line, Kind::Live(flow))) = line.as_ref().map(|l| (l, &l.kind)) else {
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
            vacate(line.seat.id())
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
    async fn socket_connect(&mut self, args: usize, ret: usize) -> Result<u64, String> {
        let req = wire::request(1, args)?;
        let Some(seat) = Seat::take(Owner::of(&self.vm)) else {
            return self.refuse(ret, Failure::Large);
        };
        let vm = self.vm.clone();
        let allow = granted(&vm);
        let id = seat.id();
        let call = on_io(socket::connect(req, &allow, move || vacate(id)));
        let Some(res) = self.stop.until(call).await else {
            return Ok(1);
        };
        self.report_key(&res);
        match res {
            Ok(socket) => wire::plain(ret, self.lines.add(seat, Kind::Socket(socket)))?,
            Err(e) => return self.refuse(ret, e),
        }
        Ok(0)
    }
    async fn socket_next(&mut self, args: usize, ret: usize) -> Result<u64, String> {
        let line = self.line(Resource::Socket(wire::id(args)?));
        let Some((line, Kind::Socket(socket))) = line.as_ref().map(|l| (l, &l.kind)) else {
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
        let line = self.line(Resource::Socket(id));
        let Some(Kind::Socket(socket)) = line.as_ref().map(|l| &l.kind) else {
            return self.refuse(ret, Failure::Closed);
        };
        match self.stop.until(socket.send(message)).await {
            None => return Ok(1),
            Some(Err(e)) => return self.refuse(ret, e),
            Some(Ok(())) => wire::plain(ret, 0)?,
        }
        Ok(0)
    }
    fn line(&self, resource: Resource) -> Option<Arc<Line>> {
        Line::find(Owner::of(&self.vm), resource)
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
        let why = "同一个连接上已经有一个 next 在等，不能再等一个";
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

fn granted(vm: &Vm) -> Allowed<'_> {
    let st = vm.st();
    let keys = &vm.spec.info.keys;
    Allowed {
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
            .thread_name("x-io")
            .build()
            .expect("网络调度器初始化失败")
    })
}
fn allowed(patterns: &[String], url: &Url, host: &str) -> bool {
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
        return Err(Failure::Bad("需要不含用户信息的 HTTP 或 HTTPS 地址".into()));
    }
    let bad = || Failure::Bad("无效的 HTTP 地址".into());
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
fn failure(e: reqwest::Error) -> Failure {
    if e.is_timeout() {
        return Failure::Timeout;
    }
    if e.is_builder() {
        return Failure::Bad("HTTP 请求格式无效".into());
    }
    let mut cause = std::error::Error::source(&e);
    while let Some(c) = cause {
        if c.is::<native_tls::Error>() {
            return Failure::Tls;
        }
        if c.is::<DnsFailure>() {
            return Failure::Dns;
        }
        cause = c.source();
    }
    if e.is_connect() {
        Failure::Refused
    } else {
        Failure::Closed
    }
}
#[derive(Debug)]
struct DnsFailure;
impl std::fmt::Display for DnsFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DNS 解析失败")
    }
}
impl std::error::Error for DnsFailure {}
struct Resolver;
impl reqwest::dns::Resolve for Resolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let addrs = tokio::net::lookup_host((name.as_str().to_owned(), 0))
                .await
                .map_err(|_| DnsFailure)?;
            Ok(Box::new(addrs) as reqwest::dns::Addrs)
        })
    }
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
        let filled = tokio::time::timeout(limit, self.keys.fill(headers, &url, &host));
        let filled = filled.await.map_err(|_| Failure::Timeout)??;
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
        let location = headers.get(header::LOCATION);
        let Some(location) = location.filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308))
        else {
            return Ok(None);
        };
        let raw = location
            .to_str()
            .map_err(|_| Failure::Bad("重定向地址无效".into()))?;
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
    let sent = send(req, filled.headers, url, host, member != 2, allow);
    let sent = tokio::time::timeout_at(end, sent).await;
    let mut res = sent.unwrap_or(Err(Failure::Timeout));
    secret::mask(&mut res, &filled.secrets);
    res
}
/// 所有请求共用一个，不留着连接。建一个要把系统的证书全部读一遍，在 Linux 上约 10 毫秒。
fn client() -> Result<&'static reqwest::Client, Failure> {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .dns_resolver(Arc::new(Resolver))
        .pool_max_idle_per_host(0)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(failure)?;
    Ok(CLIENT.get_or_init(|| client))
}
async fn send(
    mut req: Request,
    mut headers: Vec<(String, header::HeaderValue)>,
    mut url: Url,
    mut host: String,
    follow: bool,
    allow: &Allowed<'_>,
) -> Result<Response, Failure> {
    let client = client()?;
    for hop in 0..=5 {
        let mut b = client.request(req.method.clone(), url.clone());
        for (name, value) in &headers {
            b = b.header(name, value)
        }
        let mut r = b.body(req.body.clone()).send().await.map_err(failure)?;
        let status = r.status().as_u16();
        if follow && hop < 5 {
            if let Some((next, there)) = allow.redirect(status, r.headers(), &url, &host)? {
                if next.origin() != url.origin() {
                    headers.clear();
                    req.body.clear()
                }
                (url, host) = (next, there);
                continue;
            }
        }
        if r.content_length().is_some_and(|n| n > LIMIT as u64) {
            return Err(Failure::Large);
        }
        let list = listed(r.headers());
        let mut body = Vec::new();
        while let Some(chunk) = r.chunk().await.map_err(failure)? {
            if chunk.len() > LIMIT - body.len() {
                return Err(Failure::Large);
            }
            body.extend_from_slice(&chunk);
        }
        return Ok(Response {
            status,
            headers: list,
            body,
        });
    }
    unreachable!()
}
