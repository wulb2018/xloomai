//! 自己开、自己关的连接，`Live`、`Socket` 用。`Http` 收完整个回答才返回，用 reqwest。
use super::*;
use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::timeout;
use url::Position;

/// 前一个地址这么久还没有连上，就同时试下一个。
const STAGGER: Duration = Duration::from_millis(250);

pub(super) trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

/// 在网络线程上做的事，不要了就停下。
pub(super) struct Job(JoinHandle<()>);
impl Job {
    pub(super) fn spawn(f: impl std::future::Future<Output = ()> + Send + 'static) -> Self {
        Self(io().spawn(f))
    }
    pub(super) fn stop(&self) {
        self.0.abort()
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.0.abort()
    }
}

/// 一个请求：地址、方法、头部和正文。
pub(super) struct Ask<'a> {
    pub url: &'a Url,
    pub method: &'a Method,
    pub headers: &'a [(String, header::HeaderValue)],
    pub body: Bytes,
}

impl Ask<'_> {
    /// 开一个新的连接发出去，收到状态码和头部就返回。`limit` 是连上、收到头部各自最多等多久。
    pub(super) async fn send(
        self,
        limit: Duration,
    ) -> Result<(hyper::Response<Incoming>, Job), Failure> {
        let wire = timeout(limit, connect(self.url));
        let wire = wire.await.map_err(|_| Failure::Timeout)??;
        let bad = |_| Failure::Bad("HTTP 请求格式无效".into());
        let mut req = hyper::Request::builder()
            .method(self.method.clone())
            .uri(&self.url[Position::BeforePath..Position::AfterQuery])
            .header(
                header::HOST,
                &self.url[Position::BeforeHost..Position::AfterPort],
            );
        for (name, value) in self.headers {
            req = req.header(name, value);
        }
        let mut req = req.body(Full::new(self.body)).map_err(bad)?;
        let any = header::HeaderValue::from_static("*/*");
        req.headers_mut().entry(header::ACCEPT).or_insert(any);
        let reply = async {
            let (mut sender, wire) = http1::handshake(TokioIo::new(wire))
                .await
                .map_err(|_| Failure::Closed)?;
            let job = Job::spawn(async {
                let _ = wire.with_upgrades().await;
            });
            let res = sender.send_request(req).await;
            Ok((res.map_err(|_| Failure::Closed)?, job))
        };
        timeout(limit, reply).await.map_err(|_| Failure::Timeout)?
    }
}

async fn connect(url: &Url) -> Result<Box<dyn Duplex>, Failure> {
    let host = url.host_str().unwrap_or_default();
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let port = url.port_or_known_default().unwrap_or_default();
    let addrs = tokio::net::lookup_host((host, port)).await;
    let mut addrs = addrs.map_err(|_| Failure::Dns)?;
    let mut tries = JoinSet::new();
    let tcp = loop {
        let next = addrs.next();
        // 都试过了就一直等下去，等的是已经在连的。
        let wait = next.map_or(Duration::MAX, |_| STAGGER);
        match next {
            Some(addr) => drop(tries.spawn(TcpStream::connect(addr))),
            None if tries.is_empty() => return Err(Failure::Refused),
            None => {}
        }
        if let Ok(Some(Ok(Ok(tcp)))) = timeout(wait, tries.join_next()).await {
            break tcp;
        }
    };
    let _ = tcp.set_nodelay(true);
    if url.scheme() != "https" {
        return Ok(Box::new(tcp));
    }
    let tls = tls()?.connect(host, tcp).await;
    Ok(Box::new(tls.map_err(|_| Failure::Tls)?))
}

/// 用系统的根证书。读一次就留着。
fn tls() -> Result<&'static tokio_native_tls::TlsConnector, Failure> {
    static TLS: std::sync::OnceLock<tokio_native_tls::TlsConnector> = std::sync::OnceLock::new();
    if let Some(tls) = TLS.get() {
        return Ok(tls);
    }
    let tls = native_tls::TlsConnector::new().map_err(|_| Failure::Tls)?;
    Ok(TLS.get_or_init(|| tls.into()))
}
