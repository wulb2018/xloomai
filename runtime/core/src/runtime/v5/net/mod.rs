//! N1。未绑定到普通提供方的 Http@1 由宿主处理。镜像和宿主各自授权，取交集。
use super::*;
use reqwest::{header, Method, Url};
mod gateway;
mod secret;
mod wire;
pub(in crate::runtime) use gateway::Gateway;
pub use gateway::Listening;
pub(in crate::runtime) use secret::Policy;
type Headers = Vec<(String, String)>;
const HTTP: &str = "std.net.Http";
/// 由宿主提供、要网络范围的接口：`need` 了其中一个 @1 的线才能有 key 行，测试里要先织入假的提供方。
/// Live、Socket 的提供方还没有做，真宿主织入时报缺少提供方。x_xir::is_net_client 合进来以后换成它。
pub(super) fn client(iface: &str) -> bool {
    matches!(iface, HTTP | "std.net.Live" | "std.net.Socket")
}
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
        .filter(|i| i.name == HTTP)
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
    pub(super) fn builtin_http(&self, port: usize) -> bool {
        let Some(key) = self.vm.spec.needs.get(port) else {
            return false;
        };
        let st = self.vm.st();
        let f = &st.strands[&self.vm.id];
        f.committed.as_ref().is_some_and(|c| !c.contains_key(key))
            && f.needs
                .iter()
                .any(|n| n.key == *key && n.iface.name == HTTP && !n.optional)
    }
    pub(super) async fn http(
        &mut self,
        member: usize,
        args: usize,
        ret: usize,
        act: bool,
    ) -> Result<u64, String> {
        if self.vm.clock.is_virtual() {
            return Err("offline：测试未绑定 std.net.Http".into());
        }
        if member > 2 || act || self.vm.spec.info.abi_version != v6::VERSION {
            return Err("无效的 Http 调用".into());
        }
        let req = wire::request(member, args)?;
        let info = &self.vm.spec.info;
        let (strand, policy, keys) = {
            let st = self.vm.st();
            let strand = st.name(self.vm.id);
            let keys = st.keys.access(&strand, &info.keys);
            (strand, st.net_allow.clone(), keys)
        };
        let call = fetch(req, member, &info.nets, &policy, &keys);
        let Some(res) = self.stop.until(call).await else {
            return Ok(1);
        };
        if let Err(Failure::Key { name: key, reason }) = &res {
            self.vm.st().events.push(Event::KeyRefused {
                id: self.vm.id,
                name: strand,
                key: key.clone(),
                reason: reason.clone(),
            });
        }
        wire::result(&self.temp, ret, res)?;
        Ok(0)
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
    manifest: &[String],
    policy: &[String],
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
    if !allowed(manifest, url, &host) || !allowed(policy, url, &host) {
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
// 让 X 调度器持有 Future。取消时直接丢弃等待，网络线程不持有调用帧。
async fn fetch(
    mut req: Request,
    member: usize,
    manifest: &[String],
    policy: &[String],
    keys: &secret::Access<'_>,
) -> Result<Response, Failure> {
    if member == 1 && !matches!(req.method, Method::GET | Method::HEAD) {
        return Err(Failure::NotRead);
    }
    let url = Url::parse(&req.url).map_err(|e| Failure::Bad(e.to_string()))?;
    let host = check(&url, &req.url, None, manifest, policy).map_err(|e| {
        if matches!(e, Failure::Denied(_)) {
            Failure::Denied(req.url.clone())
        } else {
            e
        }
    })?;
    if req.timeout.is_zero() {
        return Err(Failure::Timeout);
    }
    let mut work = std::pin::pin!(async {
        let end = tokio::time::Instant::now() + req.timeout;
        let headers = std::mem::take(&mut req.headers);
        let filled = tokio::time::timeout_at(end, keys.fill(headers, &url, &host));
        let filled = filled.await.map_err(|_| Failure::Timeout)??;
        let sent = send(req, filled.headers, url, host, member, manifest, policy);
        let sent = tokio::time::timeout_at(end, sent).await;
        let mut res = sent.unwrap_or(Err(Failure::Timeout));
        secret::mask(&mut res, &filled.secrets);
        res
    });
    std::future::poll_fn(|cx| {
        let _entered = io().enter();
        std::future::Future::poll(work.as_mut(), cx)
    })
    .await
}
/// 所有请求共用一个，不留着连接。建一个要把系统的证书全部读一遍，在 Linux 上约 10 毫秒。
fn http_client() -> Result<&'static reqwest::Client, Failure> {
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
    member: usize,
    manifest: &[String],
    policy: &[String],
) -> Result<Response, Failure> {
    let client = http_client()?;
    for hop in 0..=5 {
        let mut b = client.request(req.method.clone(), url.clone());
        for (name, value) in &headers {
            b = b.header(name, value)
        }
        let mut r = b.body(req.body.clone()).send().await.map_err(failure)?;
        let status = r.status().as_u16();
        if member != 2 && hop < 5 && matches!(status, 301 | 302 | 303 | 307 | 308) {
            if let Some(location) = r.headers().get(header::LOCATION) {
                let raw = location
                    .to_str()
                    .map_err(|_| Failure::Bad("重定向地址无效".into()))?;
                let next = url.join(raw).map_err(|e| Failure::Bad(e.to_string()))?;
                host = check(&next, raw, Some((&url, &host)), manifest, policy)?;
                if next.origin() != url.origin() {
                    headers.clear();
                    req.body.clear()
                }
                url = next;
                continue;
            }
        }
        if r.content_length().is_some_and(|n| n > LIMIT as u64) {
            return Err(Failure::Large);
        }
        let list = r
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();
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
