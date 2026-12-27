//! Bounded HTTP for trusted native providers. The caller must authorize the
//! destination, operation and credential before constructing a Request.
pub use reqwest::{header, header::HeaderMap, Url};
use reqwest::{multipart, redirect::Policy, Client};
use std::{
    collections::BTreeMap,
    net::IpAddr,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};

/// No redirects or automatic retries. Public pages additionally require
/// a direct connection to a pinned public IPv4 address.
#[derive(Clone, Copy, PartialEq)]
pub enum Access {
    Approved,
    PublicPage,
}

pub enum Payload {
    Get,
    Text(String),
    Binary {
        data: Vec<u8>,
        media: String,
    },
    Form {
        fields: BTreeMap<String, String>,
        name: String,
        filename: String,
        media: String,
        data: Vec<u8>,
    },
}

pub struct Request {
    pub url: Url,
    pub access: Access,
    pub headers: HeaderMap,
    pub payload: Payload,
    pub read: bool,
    pub max_bytes: usize,
    pub connect_timeout: Duration,
}

pub struct Reply {
    pub headers: BTreeMap<String, String>,
    pub body: String,
    /// More lines might follow. Only the X program decides when to stop.
    pub streaming: bool,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    Address,
    PublicOnly,
    Resolution,
    Build,
    Connection,
    Status(reqwest::StatusCode),
    Read,
    Utf8,
    Limit,
    Deadline,
    Cancelled,
    Incomplete,
}

pub type Result<T> = std::result::Result<T, Error>;
pub type Delivery = Result<Reply>;

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [first, second, ..] = ip.octets();
            let reserved = ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_documentation()
                || first == 100 && (64..128).contains(&second)
                || first == 198 && matches!(second, 18 | 19)
                || matches!(ip.octets(), [192, 0, 0, _]);
            (1..224).contains(&first) && !reserved
        }
        IpAddr::V6(_) => false,
    }
}

async fn client(request: &Request) -> Result<Client> {
    let url = &request.url;
    let host = url.host_str().ok_or(Error::Address)?;
    let local = matches!(host, "127.0.0.1" | "localhost" | "[::1]");
    let page = request.access == Access::PublicPage;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https" || url.scheme() == "http" && (page || local))
        || (url.scheme() != "https" && request.headers.values().any(|v| v.is_sensitive()))
    {
        return Err(Error::Address);
    }
    // The HTTP stack owns routing, message framing and proxy authentication.
    for name in request.headers.keys() {
        if matches!(
            name.as_str(),
            "host" | "content-length" | "transfer-encoding" | "connection" | "proxy-authorization"
        ) || (page && matches!(name.as_str(), "cookie" | "authorization"))
        {
            return Err(Error::Address);
        }
    }
    let mut builder = Client::builder()
        .connect_timeout(request.connect_timeout)
        .retry(reqwest::retry::never())
        .redirect(Policy::none());
    if page {
        let port = url.port_or_known_default().ok_or(Error::Address)?;
        if !matches!(request.payload, Payload::Get)
            || !host.contains('.')
            || !matches!(port, 80 | 443)
            || request.headers.values().any(|v| v.is_sensitive())
        {
            return Err(Error::PublicOnly);
        }
        let address = tokio::net::lookup_host((host, port))
            .await
            .map_err(|_| Error::Resolution)?
            .find(|addr| public(addr.ip()))
            .ok_or(Error::PublicOnly)?;
        builder = builder.no_proxy().resolve(host, address);
    } else if local || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()) {
        // Local data must never be forwarded to a configured system proxy.
        builder = builder.no_proxy();
    }
    builder.build().map_err(|_| Error::Build)
}

fn upload(data: Vec<u8>) -> reqwest::Body {
    let chunks = futures_util::stream::unfold(bytes::Bytes::from(data), |mut data| async move {
        if data.is_empty() {
            return None;
        }
        tokio::task::yield_now().await;
        let block = data.split_to(data.len().min(16 * 1024));
        Some((Ok::<_, std::io::Error>(block), data))
    });
    reqwest::Body::wrap_stream(chunks)
}

fn build(client: &Client, url: Url, payload: Payload) -> Result<reqwest::RequestBuilder> {
    Ok(match payload {
        Payload::Get => client.get(url),
        Payload::Text(body) => client.post(url).body(body),
        Payload::Binary { data, media } => client
            .post(url)
            .header(header::CONTENT_TYPE, media)
            .header(header::CONTENT_LENGTH, data.len())
            .body(upload(data)),
        Payload::Form {
            fields,
            name,
            filename,
            media,
            data,
        } => {
            let len = data.len() as u64;
            let part = multipart::Part::stream_with_length(upload(data), len)
                .file_name(filename)
                .mime_str(&media)
                .map_err(|_| Error::Build)?;
            let mut form = multipart::Form::new();
            for (field, value) in fields {
                form = form.text(field, value);
            }
            client.post(url).multipart(form.part(name, part))
        }
    })
}

// Keep complete lines together. UTF-8 code points may straddle any two chunks.
// This layer knows no event names, request IDs or JSON protocol.
async fn transfer(request: Request, stream: Option<&mpsc::Sender<Delivery>>) -> Delivery {
    let client = client(&request).await?;
    let mut response = build(&client, request.url, request.payload)?
        .headers(request.headers)
        .send()
        .await
        .map_err(|_| Error::Connection)?;
    if !response.status().is_success() {
        return Err(Error::Status(response.status()));
    }
    let headers: BTreeMap<_, _> = response
        .headers()
        .iter()
        .filter_map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned())))
        .collect();
    let lines = stream.filter(|_| {
        headers.get("content-type").is_some_and(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("text/event-stream")
        })
    });
    let mut buffer = Vec::new();
    let mut total = 0;
    if request.read {
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Read)? {
            if chunk.len() > request.max_bytes - total {
                return Err(Error::Limit);
            }
            total += chunk.len();
            if let Some(tx) = lines {
                if let Some(last) = chunk.iter().rposition(|b| matches!(b, b'\r' | b'\n')) {
                    buffer.extend_from_slice(&chunk[..=last]);
                    let body =
                        String::from_utf8(std::mem::take(&mut buffer)).map_err(|_| Error::Utf8)?;
                    let packet = Reply {
                        headers: headers.clone(),
                        body,
                        streaming: true,
                        total: total - (chunk.len() - last - 1),
                    };
                    tx.send(Ok(packet)).await.map_err(|_| Error::Cancelled)?;
                    buffer.extend_from_slice(&chunk[last + 1..]);
                    continue;
                }
            }
            buffer.extend_from_slice(&chunk);
        }
        if lines.is_some() {
            return Err(Error::Incomplete);
        }
    }
    Ok(Reply {
        headers,
        body: String::from_utf8(buffer).map_err(|_| Error::Utf8)?,
        streaming: false,
        total,
    })
}

/// Call once on a blocking worker. A single deadline includes DNS, upload,
/// body and a full delivery queue. Dropping the listener cancels the request.
/// For event-stream responses consume whole lines until the application has
/// its answer, then cancel. EOF before that point is an incomplete response.
pub fn run(
    request: Request,
    deadline: Instant,
    cancel: oneshot::Receiver<()>,
    stream: Option<&mpsc::Sender<Delivery>>,
) -> Delivery {
    if deadline <= Instant::now() {
        return Err(Error::Deadline);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::Build)?;
    let result = runtime.block_on(async {
        tokio::select! {
            biased;
            _ = cancel => Err(Error::Cancelled),
            _ = tokio::time::sleep_until(deadline.into()) => Err(Error::Deadline),
            data = transfer(request,stream) => data,
        }
    });
    runtime.shutdown_background();
    result
}
