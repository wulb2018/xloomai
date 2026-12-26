//! One bounded HTTP/1.1 exchange on a listener supplied by the host.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
const MAX: usize = 16 << 20;
const HEAD: usize = 32768;
pub struct Service {
    pub socket: TcpListener,
    pub authority: String,
    pub tls: Option<native_tls::TlsAcceptor>,
    pub origins: Vec<String>,
}
struct Request {
    method: u32,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}
enum Phase {
    Ready,
    Body {
        remaining: Option<usize>,
        empty: bool,
    },
    Socket,
    Done,
    Failed,
}
pub(super) struct Exchange {
    pipe: Pipe,
    request: Request,
    phase: Phase,
    incoming: Vec<u8>,
    fragment: Option<(u8, Vec<u8>)>,
    pending: Option<(u8, Vec<u8>)>,
}
impl Pipe {
    fn read_into(&mut self, buf: &mut [u8]) -> ResultIo<usize> {
        match self {
            Self::Raw(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
    fn send_all(
        &mut self,
        mut bytes: &[u8],
        end: Instant,
        stop: &impl Fn() -> bool,
    ) -> ResultIo<()> {
        while !bytes.is_empty() {
            let n = wait(end, stop, || match self {
                Self::Raw(s) => s.write(bytes),
                Self::Tls(s) => s.write(bytes),
            })?
            .ok_or_else(late)?;
            if n == 0 {
                return Err(closed());
            }
            bytes = &bytes[n..];
        }
        Ok(())
    }
}
fn fill(
    pipe: &mut Pipe,
    bytes: &mut Vec<u8>,
    n: usize,
    end: Instant,
    stop: &impl Fn() -> bool,
) -> ResultIo<()> {
    let mut buf = [0; 8192];
    while bytes.len() < n {
        let take = (n - bytes.len()).min(buf.len());
        let count = wait(end, stop, || pipe.read_into(&mut buf[..take]))?.ok_or_else(late)?;
        if count == 0 {
            return Err(closed());
        }
        bytes.extend(&buf[..count])
    }
    Ok(())
}
fn single<'a>(headers: &'a [(String, String)], key: &str) -> ResultIo<Option<&'a str>> {
    let mut found = headers.iter().filter(|(k, _)| k == key);
    let first = found.next().map(|(_, v)| v.as_str());
    if found.next().is_some() {
        return Err(bad());
    }
    Ok(first)
}
fn length(value: &str) -> ResultIo<usize> {
    if !value.as_bytes().iter().all(u8::is_ascii_digit) {
        return Err(bad());
    }
    value.parse().map_err(|_| bad())
}
fn request(
    pipe: &mut Pipe,
    service: &Service,
    end: Instant,
    stop: &impl Fn() -> bool,
) -> ResultIo<Request> {
    let mut bytes = Vec::new();
    let mut buf = [0u8; 4096];
    while !bytes.windows(4).any(|s| s == b"\r\n\r\n") {
        if bytes.len() >= HEAD {
            return Err(bad());
        }
        let n = wait(end, stop, || pipe.read_into(&mut buf))?.ok_or_else(late)?;
        if n == 0 {
            return Err(closed());
        }
        bytes.extend(&buf[..n]);
    }
    let mut storage = [httparse::EMPTY_HEADER; 64];
    let mut req = httparse::Request::new(&mut storage);
    let httparse::Status::Complete(start) = req.parse(&bytes).map_err(|_| bad())? else {
        return Err(bad());
    };
    if start > HEAD || req.version != Some(1) {
        return Err(bad());
    }
    let method = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"]
        .iter()
        .position(|&m| Some(m) == req.method)
        .ok_or_else(bad)? as u32;
    let target = req.path.ok_or_else(bad)?;
    if !target.starts_with('/') || target.starts_with("//") || target.contains(['#', '\\']) {
        return Err(bad());
    }
    let scheme = if service.tls.is_some() {
        "https"
    } else {
        "http"
    };
    let url = format!("{scheme}://{}{target}", service.authority);
    let mut headers = vec![];
    for h in req.headers.iter() {
        let k = h.name.to_ascii_lowercase();
        if matches!(k.as_str(), "transfer-encoding" | "expect" | "trailer") {
            return Err(unsupported());
        }
        let v = std::str::from_utf8(h.value).map_err(|_| bad())?;
        headers.push((k, v.to_string()));
    }
    if !single(&headers, "host")?.is_some_and(|h| h.eq_ignore_ascii_case(&service.authority)) {
        return Err(denied());
    }
    let len = single(&headers, "content-length")?
        .map(length)
        .transpose()?
        .unwrap_or(0);
    if len > MAX || bytes.len() > start + len {
        return Err(bad());
    }
    let mut body = bytes.split_off(start);
    fill(pipe, &mut body, len, end, stop)?;
    Ok(Request {
        method,
        url,
        headers,
        body,
    })
}

fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | kind];
    match payload.len() {
        n @ 0..=125 => out.push(n as u8),
        n @ 126..=65535 => {
            out.push(126);
            out.extend((n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend((n as u64).to_be_bytes());
        }
    }
    out.extend(payload);
    out
}
impl Exchange {
    pub(super) fn open(
        scope: &AccessScope,
        input: &mut Input<'_>,
        stop: &impl Fn() -> bool,
    ) -> ResultIo<Self> {
        let service = scope.policy.service.as_ref().ok_or_else(denied)?;
        let end = deadline(input)?;
        let local = service.socket.local_addr()?;
        if !scope.policy.bindings.contains(&local)
            || !scope.authorized(&local.ip().to_string(), local.port())
        {
            return Err(denied());
        }
        let (stream, peer) = wait(end, stop, || service.socket.accept())?.ok_or_else(late)?;
        if !scope.source(peer) {
            return Err(denied());
        }
        stream.set_nonblocking(true)?;
        let mut pipe = if let Some(tls) = &service.tls {
            handshake(tls.accept(stream), end, stop)?
        } else {
            Pipe::Raw(stream)
        };
        let request = request(&mut pipe, service, end, stop)?;
        Ok(Self {
            pipe,
            request,
            phase: Phase::Ready,
            incoming: vec![],
            fragment: None,
            pending: None,
        })
    }
    fn send(&mut self, bytes: &[u8], stop: &impl Fn() -> bool) -> ResultIo<()> {
        self.pipe
            .send_all(bytes, Instant::now() + Duration::from_secs(10), stop)
            .inspect_err(|_| self.phase = Phase::Failed)
    }
    fn begin(&mut self, input: &mut Input<'_>, stop: &impl Fn() -> bool) -> ResultIo<()> {
        if !matches!(self.phase, Phase::Ready) {
            return Err(bad());
        }
        let status = u16::from_le_bytes(input.take(2).ok_or_else(bad)?.try_into().unwrap());
        let n = input.count().ok_or_else(bad)?;
        if !(200..=599).contains(&status) || n > 64 {
            return Err(bad());
        }
        let empty = self.request.method == 1 || matches!(status, 204 | 205 | 304);
        let mut remaining = None;
        let mut response = format!("HTTP/1.1 {status} Response\r\nConnection: close\r\n");
        for _ in 0..n {
            let mut fields = section(input)?;
            let key = fields.string().ok_or_else(bad)?.to_ascii_lowercase();
            let value = fields.string().ok_or_else(bad)?;
            hyper::header::HeaderName::from_bytes(key.as_bytes()).map_err(|_| bad())?;
            hyper::header::HeaderValue::from_str(&value).map_err(|_| bad())?;
            match key.as_str() {
                "connection" | "transfer-encoding" | "proxy-connection" | "keep-alive"
                | "trailer" | "upgrade" | "te" => return Err(bad()),
                "content-length" => {
                    if remaining.is_some() || empty {
                        return Err(bad());
                    }
                    remaining = Some(length(&value)?);
                }
                _ => {}
            }
            response.push_str(&format!("{key}: {value}\r\n"));
            if response.len() > HEAD {
                return Err(bad());
            }
        }
        if remaining.is_none() && !empty {
            response.push_str("Transfer-Encoding: chunked\r\n")
        }
        response.push_str("\r\n");
        self.send(response.as_bytes(), stop)?;
        self.phase = Phase::Body { remaining, empty };
        Ok(())
    }
    fn upgrade(
        &mut self,
        service: &Service,
        input: &mut Input<'_>,
        stop: &impl Fn() -> bool,
    ) -> ResultIo<()> {
        let headers = &self.request.headers;
        let get = |k| single(headers, k)?.ok_or_else(bad);
        if !matches!(self.phase, Phase::Ready)
            || self.request.method != 0
            || !self.request.body.is_empty()
            || !get("upgrade")?.eq_ignore_ascii_case("websocket")
            || !get("connection")?
                .split(',')
                .any(|s| s.trim().eq_ignore_ascii_case("upgrade"))
            || get("sec-websocket-version")? != "13"
        {
            return Err(bad());
        }
        let origin = get("origin")?;
        if !service.origins.iter().any(|s| s == origin) {
            return Err(denied());
        }
        let key = get("sec-websocket-key")?;
        if STANDARD.decode(key).map_err(|_| bad())?.len() != 16 {
            return Err(bad());
        }
        let hash =
            net::websocket_accept(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
        let mut answer=format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n",STANDARD.encode(hash));
        if let Some(p) = input.option().ok_or_else(bad)? {
            hyper::header::HeaderName::from_bytes(p.as_bytes()).map_err(|_| bad())?;
            if !get("sec-websocket-protocol")?
                .split(',')
                .any(|s| s.trim() == p)
            {
                return Err(denied());
            }
            answer.push_str(&format!("Sec-WebSocket-Protocol: {p}\r\n"))
        }
        answer.push_str("\r\n");
        self.send(answer.as_bytes(), stop)?;
        self.phase = Phase::Socket;
        Ok(())
    }

    fn next(&mut self, end: Instant, stop: &impl Fn() -> bool) -> ResultIo<()> {
        let mut first = true;
        while self.pending.is_none() {
            if !first && Instant::now() >= end {
                return Err(late());
            }
            first = false;
            let buf = &mut self.incoming;
            fill(&mut self.pipe, buf, 2, end, stop)?;
            let fin = buf[0] & 128 != 0;
            let code = buf[0] & 15;
            if buf[0] & 112 != 0 || buf[1] & 128 == 0 {
                return Err(bad());
            }
            let n = buf[1] & 127;
            let at = match n {
                126 => 4,
                127 => 10,
                _ => 2,
            };
            fill(&mut self.pipe, buf, at + 4, end, stop)?;
            let len = match n {
                126 => u16::from_be_bytes(buf[2..4].try_into().unwrap()) as usize,
                127 => u64::from_be_bytes(buf[2..10].try_into().unwrap()) as usize,
                _ => n as usize,
            };
            if len > MAX
                || n == 126 && len < 126
                || n == 127 && len <= 65535
                || code >= 8 && (!fin || len > 125)
            {
                return Err(bad());
            }
            fill(&mut self.pipe, buf, at + 4 + len, end, stop)?;
            let mut payload = buf.split_off(at + 4);
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= buf[at + i % 4]
            }
            buf.clear();
            match code {
                8 => {
                    if len == 1 {
                        return Err(bad());
                    }
                    if len >= 2 {
                        let c = u16::from_be_bytes([payload[0], payload[1]]);
                        if !matches!(c,1000..=1003|1007..=1014|3000..=4999)
                            || std::str::from_utf8(&payload[2..]).is_err()
                        {
                            return Err(bad());
                        }
                    }
                    self.send(&frame(8, &payload), stop)?;
                    self.phase = Phase::Done;
                    return Ok(());
                }
                9 => self.send(&frame(10, &payload), stop)?,
                10 => {}
                1 | 2 if self.fragment.is_none() => self.fragment = Some((code, payload)),
                0 => {
                    let (_, body) = self.fragment.as_mut().ok_or_else(bad)?;
                    if body.len() + len > MAX {
                        return Err(bad());
                    }
                    body.extend(payload);
                }
                _ => return Err(bad()),
            }
            if code < 8 && fin {
                let msg = self.fragment.take().ok_or_else(bad)?;
                if msg.0 == 1 && std::str::from_utf8(&msg.1).is_err() {
                    return Err(bad());
                }
                self.pending = Some(msg)
            }
        }
        Ok(())
    }
    pub(super) fn accept(&mut self) {
        self.pending.take();
    }
    pub(super) fn call(
        &mut self,
        scope: &AccessScope,
        index: usize,
        input: &mut Input<'_>,
        stop: &impl Fn() -> bool,
        out: &mut Output,
    ) -> ResultIo<Option<u64>> {
        match index {
            1 if matches!(self.phase, Phase::Ready) => {
                let req = &self.request;
                out.record(|o| {
                    system::choice(o, req.method);
                    o.string(&req.url);
                    o.list(&req.headers, |o, (k, v)| {
                        o.string(k).string(v);
                    });
                    o.bytes(&req.body).i64(10000000000);
                })
            }
            2 => self.begin(input, stop)?,
            3 => {
                let Phase::Body { remaining, empty } = self.phase else {
                    return Err(bad());
                };
                let b = input.bytes().ok_or_else(bad)?;
                if empty || b.len() > MAX {
                    return Err(bad());
                }
                if let Some(n) = remaining {
                    if n < b.len() {
                        return Err(bad());
                    }
                    self.send(&b, stop)?;
                    self.phase = Phase::Body {
                        remaining: Some(n - b.len()),
                        empty,
                    };
                } else if !b.is_empty() {
                    self.send(format!("{:x}\r\n", b.len()).as_bytes(), stop)?;
                    self.send(&b, stop)?;
                    self.send(b"\r\n", stop)?;
                }
            }
            4 => {
                let Phase::Body { remaining, empty } = self.phase else {
                    return Err(bad());
                };
                if remaining.is_some_and(|n| n != 0) {
                    return Err(bad());
                }
                if !empty && remaining.is_none() {
                    self.send(b"0\r\n\r\n", stop)?
                }
                self.phase = Phase::Done;
            }
            5 => self.upgrade(
                scope.policy.service.as_ref().ok_or_else(denied)?,
                input,
                stop,
            )?,
            6 if matches!(self.phase, Phase::Socket) => {
                self.next(deadline(input)?, stop).inspect_err(|e| {
                    if e.kind() != io::ErrorKind::TimedOut {
                        self.phase = Phase::Failed
                    }
                })?;
                out.option(&self.pending, |o, (code, b)| {
                    o.u32((*code - 1) as u32).record(|o| {
                        o.bytes(b);
                    })
                });
                return Ok(self.pending.as_ref().map(|_| 1));
            }
            7 if matches!(self.phase, Phase::Socket) => {
                let (tag, mut f) = case(input)?;
                let body = f.bytes().ok_or_else(bad)?;
                if body.len() > MAX || tag > 1 {
                    return Err(bad());
                }
                self.send(&frame(tag as u8 + 1, &body), stop)?;
            }
            _ => return Err(bad()),
        }
        Ok(None)
    }
}
