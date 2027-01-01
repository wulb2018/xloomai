//! Http、Live、Socket 共用的单次连接。连接任务跟随本运行时的撤销信号。
use super::*;
use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::timeout;
use url::Position;

/// 前一个地址这么久还没有连上，就同时试下一个。
const STAGGER: Duration = Duration::from_millis(250);

pub(super) trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

// 单次 poll 也可能连续发送多帧。在 TLS 下层逐次核准写入，排空覆盖实际 TCP 对象。
struct Transport {
    tcp: TcpStream,
    permit: Arc<Permit>,
}
impl AsyncRead for Transport {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.tcp).poll_read(cx, buf)
    }
}
impl AsyncWrite for Transport {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        if self.permit.revoked() {
            return Poll::Ready(Err(std::io::ErrorKind::PermissionDenied.into()));
        }
        Pin::new(&mut self.tcp).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.tcp).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.tcp).poll_shutdown(cx)
    }
}

/// 在网络线程上做的事，不要了就停下。
pub(super) struct Job(JoinHandle<()>);
impl Job {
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
        permit: &Arc<Permit>,
    ) -> Result<(hyper::Response<Incoming>, Job), Failure> {
        permit.check()?;
        let wire = timeout(limit, connect(self.url, permit));
        let wire = wire.await.map_err(|_| Failure::Timeout)??;
        let bad = |_| Failure::Bad("invalid HTTP request".into());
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
            let job = Job(permit.spawn(async {
                let _ = wire.with_upgrades().await;
            }));
            permit.check()?;
            let res = sender.send_request(req).await;
            Ok((res.map_err(|_| Failure::Closed)?, job))
        };
        timeout(limit, reply).await.map_err(|_| Failure::Timeout)?
    }
}

async fn connect(url: &Url, permit: &Arc<Permit>) -> Result<Box<dyn Duplex>, Failure> {
    let host = url.host_str().unwrap_or_default();
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let port = url.port_or_known_default().unwrap_or_default();
    // 系统解析一旦开始未必可取消，保留登记直到系统调用真的返回。
    let name = host.to_owned();
    let resolving = permit.clone();
    let mut addrs = io()
        .spawn_blocking(move || {
            use std::net::ToSocketAddrs;
            resolving.check()?;
            (name.as_str(), port)
                .to_socket_addrs()
                .map_err(|_| Failure::Dns)
        })
        .await
        .map_err(|_| Failure::Dns)??;
    permit.check()?;
    let mut tries = JoinSet::new();
    let tcp = loop {
        permit.check()?;
        let next = addrs.next();
        // 都试过了就一直等下去，等的是已经在连的。
        let wait = next.map_or(Duration::MAX, |_| STAGGER);
        match next {
            Some(addr) => {
                let connecting = permit.clone();
                tries.spawn(async move { connecting.until(TcpStream::connect(addr)).await });
            }
            None if tries.is_empty() => return Err(Failure::Refused),
            None => {}
        }
        if let Ok(Some(Ok(Some(Ok(tcp))))) = timeout(wait, tries.join_next()).await {
            break tcp;
        }
    };
    let _ = tcp.set_nodelay(true);
    let tcp = Transport {
        tcp,
        permit: permit.clone(),
    };
    if url.scheme() != "https" {
        return Ok(Box::new(tcp));
    }
    let connector = tls()?;
    permit.check()?;
    let tls = connector.connect(host, tcp).await;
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
