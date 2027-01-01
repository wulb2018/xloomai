//! 连一个网址：MCP 的 Streamable HTTP。每条消息发一次 POST，回答是一份 JSON 或者一串事件。
//!
//! 每次请求用一个新连接，连接都记在 `Sockets` 里，停掉服务时一起关上，等着的线程马上返回。

use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::channel,
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use base64::{engine::general_purpose::STANDARD, Engine};
use native_tls::{Certificate, Protocol, TlsConnector};
use serde_json::{json, Value};
use url::{Host, Url};

use crate::{
    after, lock,
    proxy::Setup,
    wire::{self, Fault, Inbox, MAX},
};

/// 连一个地址最多等这么久。
const CONNECT: Duration = Duration::from_secs(10);
/// 等通知的连接这么久没有动静，就当它断了，重新连。
const IDLE: Duration = Duration::from_secs(300);
/// 回答的开头，以及出错时的正文，最多读这么多。
const HEAD: u64 = 64 << 10;

/// 检查网址和请求头能不能用。
pub fn check(url: &str, headers: &[(String, String)]) -> Result<Url, String> {
    let parsed = Url::parse(url).map_err(|_| format!("invalid URL: {url}"))?;
    let host = parsed.host().ok_or_else(|| format!("invalid URL: {url}"))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(
            "the URL cannot contain a user name or password; put the key in headers".into(),
        );
    }
    match parsed.scheme() {
        "https" => {}
        "http" if is_local(&host) => {}
        _ => {
            return Err(
                "the URL must start with https://; only servers on this computer can use http://"
                    .into(),
            )
        }
    }
    for (name, value) in headers {
        if !is_token(name) {
            return Err(format!("invalid name in headers: {name}"));
        }
        if value.contains(|c: char| c.is_control() && c != '\t') {
            return Err(format!(
                "the value of {name} in headers cannot contain characters such as line breaks"
            ));
        }
        let ours = ["host", "content-length", "transfer-encoding", "connection"];
        if ours.iter().any(|o| o.eq_ignore_ascii_case(name)) {
            return Err(format!(
                "headers cannot contain {name}; the program sets it"
            ));
        }
    }
    Ok(parsed)
}

fn is_local(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(name) => name.eq_ignore_ascii_case("localhost"),
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
    }
}

pub fn is_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// 新版协议里放进请求头的值：不能直接写的，换成 base64。
pub fn header_value(text: &str) -> String {
    let plain = text.bytes().all(|b| matches!(b, b'\t' | 0x20..=0x7E))
        && text.trim() == text
        && !(text.starts_with("=?base64?") && text.ends_with("?="));
    if plain {
        text.into()
    } else {
        format!("=?base64?{}?=", STANDARD.encode(text))
    }
}

/// 给用户看的网址，不带参数：参数里可能有 key。
fn show(url: &Url) -> String {
    let mut url = url.clone();
    url.set_query(None);
    url.set_fragment(None);
    url.into()
}

/// 用哪一代协议。
#[derive(Clone)]
pub enum Mode {
    /// 还没谈好。
    Fresh,
    /// 2025-11-25 和更早的：先打招呼，之后带上会话。
    Old {
        version: String,
        session: Option<String>,
    },
    /// 2026-07-28：没有会话，每次请求都写明版本。
    New { version: &'static str },
}

pub struct Web {
    url: Url,
    headers: Vec<(String, String)>,
    mode: Mutex<Mode>,
    sockets: Arc<Sockets>,
    /// 上一次连得上。
    reached: AtomicBool,
    redirected: AtomicBool,
    aborted: AtomicBool,
    unverified: AtomicBool,
    inbox: Inbox,
    /// 平时是空的，用系统的代理和证书。测试时换成假的。
    pub(crate) fake: Option<(Setup, Option<Certificate>)>,
}

#[derive(Default)]
struct Sockets {
    open: Mutex<Open>,
    closed: Condvar,
}

#[derive(Default)]
struct Open {
    closed: bool,
    next: u64,
    all: HashMap<u64, TcpStream>,
}

/// 一个记在册的连接，丢掉时从册子里划去。
struct Held(Arc<Sockets>, u64);

impl Drop for Held {
    fn drop(&mut self) {
        lock(&self.0.open).all.remove(&self.1);
    }
}

impl Sockets {
    /// `last` 是停掉以后还要发的最后一个请求。
    fn hold(self: &Arc<Self>, tcp: &TcpStream, last: bool) -> Result<Held, Fault> {
        let copy = tcp
            .try_clone()
            .map_err(|e| Fault::Broken(format!("connection error: {e}")))?;
        let mut open = lock(&self.open);
        if open.closed && !last {
            return Err(stopped());
        }
        open.next += 1;
        let id = open.next;
        open.all.insert(id, copy);
        Ok(Held(self.clone(), id))
    }

    fn is_closed(&self) -> bool {
        lock(&self.open).closed
    }

    /// 等一会儿。中途停掉了就返回 `false`。
    fn pause(&self, time: Duration) -> bool {
        let open = lock(&self.open);
        let (open, _) = self
            .closed
            .wait_timeout_while(open, time, |o| !o.closed)
            .unwrap_or_else(|e| e.into_inner());
        !open.closed
    }
}

fn stopped() -> Fault {
    Fault::Broken("already stopped".into())
}

struct Ask<'a> {
    method: &'a str,
    body: Option<String>,
    headers: Vec<(String, String)>,
    /// 没有的话一直等，但是每次最多等 `IDLE`。
    until: Option<Instant>,
    last: bool,
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Body,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn is(&self, kind: &str) -> bool {
        let given = self.header("content-type").unwrap_or("");
        given
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case(kind)
    }
}

/// 事件流读到哪里了，断开以后从这里接着读。
struct Place {
    last: Option<String>,
    retry: Duration,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            last: None,
            retry: Duration::from_secs(1),
        }
    }
}

impl Web {
    pub fn new(url: &str, headers: &[(String, String)], inbox: Inbox) -> Result<Self, String> {
        Ok(Self {
            url: check(url, headers)?,
            headers: headers.to_vec(),
            mode: Mutex::new(Mode::Fresh),
            sockets: Arc::default(),
            reached: AtomicBool::new(true),
            redirected: AtomicBool::new(false),
            aborted: AtomicBool::new(false),
            unverified: AtomicBool::new(false),
            inbox,
            fake: None,
        })
    }

    pub fn set_mode(&self, mode: Mode) {
        *lock(&self.mode) = mode;
    }

    pub fn session(&self) -> Option<String> {
        match &*lock(&self.mode) {
            Mode::Old { session, .. } => session.clone(),
            _ => None,
        }
    }

    /// 旧版打完招呼以后，记下对方选的版本。
    pub fn agreed(&self, chosen: &str) {
        if let Mode::Old { version, .. } = &mut *lock(&self.mode) {
            *version = chosen.into();
        }
    }

    pub fn is_running(&self) -> bool {
        self.reached.load(Ordering::Relaxed) && !self.sockets.is_closed()
    }

    pub fn pinned(&self) -> bool {
        self.is_running()
            && !self.unverified.load(Ordering::Acquire)
            && !self.redirected.load(Ordering::Acquire)
            && self
                .url
                .host()
                .is_some_and(|h| !matches!(h, Host::Domain(_)) && is_local(&h))
            && self
                .session()
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_graphic()))
            && !self
                .headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("mcp-session-id"))
    }

    // 严格调用只走一次 POST，不走 exchange 的跳转或 ask 的 SSE 恢复。
    pub fn pinned_ask(
        &self,
        id: u64,
        message: &Value,
        until: Instant,
        guard: impl FnOnce() -> Result<(), Fault>,
    ) -> Result<Value, Fault> {
        let ask = Ask {
            method: "POST",
            body: Some(message.to_string()),
            headers: self.mine(message),
            until: Some(until),
            last: false,
        };
        let mut reply = self.once_guarded(&self.url, &ask, guard)?;
        if !(200..300).contains(&reply.status)
            || reply
                .headers
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("mcp-session-id"))
                .count()
                > 1
            || reply
                .header("mcp-session-id")
                .is_some_and(|v| Some(v) != self.session().as_deref())
        {
            self.unverified.store(true, Ordering::Release);
            return Err(Fault::Broken("cannot verify the session".into()));
        }
        // 核验路径只接受单响应，不为服务端的请求另发网络消息。
        let one = |v: Value| {
            if v.get("method").is_some() {
                self.inbox.hear(&v);
                return Err(stopped());
            }
            if wire::id(&v) != Some(id) {
                return Err(stopped());
            }
            Ok(v)
        };
        if reply.is("text/event-stream") {
            let mut from = BufReader::new(reply.body);
            let mut place = Place::default();
            while let Some(data) =
                event(&mut from, &mut place).map_err(|e| self.cut(e, Some(until)))?
            {
                if !data.is_empty() {
                    return one(serde_json::from_str(&data).map_err(|_| stopped())?);
                }
            }
            return Err(stopped());
        }
        let bytes = read_all(&mut reply.body, MAX as u64).map_err(|e| self.cut(e, Some(until)))?;
        one(serde_json::from_slice(&bytes).map_err(|_| stopped())?)
    }

    /// 发一个请求，等编号是 `id` 的回答。
    pub fn ask(
        &self,
        id: u64,
        message: &Value,
        extra: &[(String, String)],
        until: Instant,
    ) -> Result<Value, Fault> {
        let mode = lock(&self.mode).clone();
        let hello = message["method"] == "initialize";
        let headers = [self.mine(message), extra.to_vec()].concat();
        let reply = self.exchange(&Ask {
            method: "POST",
            body: Some(message.to_string()),
            headers,
            until: Some(until),
            last: false,
        })?;
        let mut reply = self.judge(reply, &mode, until)?;
        if hello {
            self.unverified.store(
                reply
                    .headers
                    .iter()
                    .filter(|(name, _)| name.eq_ignore_ascii_case("mcp-session-id"))
                    .count()
                    != 1,
                Ordering::Release,
            );
            let session = reply.header("mcp-session-id").map(Into::into);
            self.set_mode(Mode::Old {
                version: String::new(),
                session,
            });
        }
        let mut place = Place::default();
        loop {
            if !reply.is("text/event-stream") {
                let bytes =
                    read_all(&mut reply.body, MAX as u64).map_err(|e| self.cut(e, Some(until)))?;
                let all = serde_json::from_slice(&bytes).map_err(|_| {
                    Fault::Broken(
                        "cannot read the server's answer; this URL may not be an MCP server".into(),
                    )
                })?;
                return self.sort(all, Some(id)).ok_or_else(|| {
                    Fault::Broken("the server gave no answer to this request".into())
                });
            }
            match self.follow(reply, Some(id), &mut place, Some(until)) {
                Ok(Some(answer)) => return Ok(answer),
                Err(Fault::Late) => return Err(Fault::Late),
                // stop 先标记关闭，再 shutdown。阻塞读也可能被唤醒为 EOF，
                // 这时既不是对端断流，也不应按旧协议重连。
                Ok(None) if self.sockets.is_closed() => return Err(stopped()),
                // 旧版允许先断开，过一会儿凭编号接着问。
                Ok(None) | Err(_)
                    if place.last.is_some() && matches!(mode, Mode::Fresh | Mode::Old { .. }) => {}
                Ok(None) => {
                    return Err(Fault::Broken(
                        "the server disconnected before giving a result".into(),
                    ))
                }
                Err(e) => return Err(e),
            }
            let left = until.saturating_duration_since(Instant::now());
            if !self.sockets.pause(place.retry.min(left)) {
                return Err(stopped());
            }
            let again = self.exchange(&self.get(&place, Some(until)))?;
            reply = self.judge(again, &mode, until)?;
            if !reply.is("text/event-stream") {
                return Err(Fault::Broken(
                    "the server disconnected before giving a result".into(),
                ));
            }
        }
    }

    /// 发一条不用回答的消息。
    pub fn tell(&self, message: &Value, until: Instant) {
        let _ = self.exchange(&Ask {
            method: "POST",
            body: Some(message.to_string()),
            headers: self.mine(message),
            until: Some(until),
            last: false,
        });
    }

    /// 一直听服务主动发来的通知，直到停掉，或者服务不支持。
    pub fn listen(&self) {
        let mut wait = Duration::from_secs(1);
        let mut place = Place::default();
        for n in 1.. {
            let began = Instant::now();
            let mode = lock(&self.mode).clone();
            let ask = match &mode {
                Mode::New { version } => {
                    let message = json!({
                        "jsonrpc": "2.0",
                        "id": format!("listen-{n}"),
                        "method": "subscriptions/listen",
                        "params": {"notifications": {"toolsListChanged": true}, "_meta": crate::meta(version)},
                    });
                    Ask {
                        method: "POST",
                        headers: self.mine(&message),
                        body: Some(message.to_string()),
                        until: None,
                        last: false,
                    }
                }
                _ => self.get(&place, None),
            };
            match self
                .exchange(&ask)
                .and_then(|r| self.judge(r, &mode, after(CONNECT)))
            {
                Ok(reply) if reply.is("text/event-stream") => {
                    // 断开的这段时间里可能有变化。
                    if n > 1 {
                        self.inbox.changed();
                    }
                    let _ = self.follow(reply, None, &mut place, None);
                    self.inbox.invalidate();
                }
                Ok(_) | Err(Fault::Refused { .. }) => return,
                Err(Fault::Status(code, _)) if code < 500 && code != 408 && code != 429 => return,
                Err(_) => {}
            }
            wait = if began.elapsed() > Duration::from_secs(30) {
                Duration::from_secs(1)
            } else {
                (wait * 2).min(Duration::from_secs(60))
            };
            if !self.sockets.pause(wait.max(place.retry)) {
                return;
            }
        }
    }

    pub fn abort(&self) {
        self.aborted.store(true, Ordering::Release);
        self.shutdown();
    }

    fn shutdown(&self) {
        {
            let mut open = lock(&self.sockets.open);
            open.closed = true;
            open.all.values().for_each(cut_off);
        }
        self.sockets.closed.notify_all();
    }

    pub fn close(self: &Arc<Self>) {
        self.shutdown();
        if !self.aborted.load(Ordering::Acquire) && self.session().is_some() {
            // 告诉服务这个会话不用了。它没收到也没关系。
            let web = self.clone();
            thread::spawn(move || {
                let _ = web.exchange(&Ask {
                    method: "DELETE",
                    body: None,
                    headers: web.mine(&Value::Null),
                    until: Some(after(Duration::from_secs(2))),
                    last: true,
                });
            });
        }
    }

    fn get(&self, place: &Place, until: Option<Instant>) -> Ask<'static> {
        let mut headers = self.mine(&Value::Null);
        if let Some(last) = &place.last {
            headers.push(("Last-Event-ID".into(), last.clone()));
        }
        Ask {
            method: "GET",
            body: None,
            headers,
            until,
            last: false,
        }
    }

    /// 协议要求带的请求头。
    fn mine(&self, message: &Value) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut add = |k: &str, v: &str| out.push((k.to_string(), v.to_string()));
        let method = message["method"].as_str().unwrap_or("");
        match &*lock(&self.mode) {
            Mode::Old { version, session } if method != "initialize" => {
                add("MCP-Protocol-Version", version);
                if let Some(session) = session {
                    add("Mcp-Session-Id", session);
                }
            }
            Mode::New { version } => {
                add("MCP-Protocol-Version", version);
                add("Mcp-Method", method);
                if method == "tools/call" {
                    add(
                        "Mcp-Name",
                        &header_value(message["params"]["name"].as_str().unwrap_or("")),
                    );
                }
            }
            _ => {}
        }
        out
    }

    /// 状态不对时换成错误。
    fn judge(&self, mut reply: Reply, mode: &Mode, until: Instant) -> Result<Reply, Fault> {
        let status = reply.status;
        if (200..300).contains(&status) {
            return Ok(reply);
        }
        if status == 404
            && matches!(
                mode,
                Mode::Old {
                    session: Some(_),
                    ..
                }
            )
        {
            self.unverified.store(true, Ordering::Release);
            return Err(Fault::Expired);
        }
        let bytes = read_all(&mut reply.body, HEAD).unwrap_or_default();
        if Instant::now() >= until {
            return Err(Fault::Late);
        }
        let text = String::from_utf8_lossy(&bytes);
        let error = serde_json::from_str::<Value>(&text)
            .ok()
            .filter(|v| v["error"].is_object());
        let why = match status {
            401 => {
                "the server needs a login, or the key is wrong (401); web login is not supported here, put the key in headers".into()
            }
            403 => "the server denied access (403); check what the key allows".into(),
            _ if error.is_some() => {
                return Err(Fault::refused(&error.unwrap_or_default()["error"]))
            }
            404 => "no MCP server at this URL (404); check the URL".into(),
            405 => "this URL is not for an MCP server (405); check the URL".into(),
            429 => "too many requests; the server asks to wait (429)".into(),
            500.. => format!("the server failed ({status})"),
            _ => format!("the server rejected the request ({status})"),
        };
        let short = text.trim();
        let useful = !reply.is("text/html") && !short.is_empty() && !matches!(status, 404 | 405);
        let more = if useful {
            format!("; it said: {}", short.chars().take(300).collect::<String>())
        } else {
            String::new()
        };
        Err(Fault::Status(status, why + &more))
    }

    /// 从收到的消息里挑出要的回答，别的照常处理。
    fn sort(&self, all: Value, want: Option<u64>) -> Option<Value> {
        let mut found = None;
        for message in wire::each(all) {
            if let Some(answer) = wire::answer(&message) {
                self.tell(&answer, after(CONNECT));
            } else if message.get("method").is_some() {
                self.inbox.hear(&message);
            } else if want.is_some() && wire::id(&message) == want {
                found = Some(message);
            }
        }
        found
    }

    /// 读事件流，读到要的回答就返回它。流结束了返回 `None`。
    fn follow(
        &self,
        reply: Reply,
        want: Option<u64>,
        place: &mut Place,
        until: Option<Instant>,
    ) -> Result<Option<Value>, Fault> {
        let mut from = BufReader::new(reply.body);
        while let Some(data) = event(&mut from, place).map_err(|e| self.cut(e, until))? {
            // 空的事件只用来给编号。
            let Ok(all) = serde_json::from_str(&data) else {
                continue;
            };
            if let Some(answer) = self.sort(all, want) {
                return Ok(Some(answer));
            }
        }
        Ok(None)
    }

    fn cut(&self, e: io::Error, until: Option<Instant>) -> Fault {
        if self.sockets.is_closed() {
            stopped()
        } else if until.is_some_and(|t| Instant::now() >= t) {
            Fault::Late
        } else {
            Fault::Broken(format!("lost the connection to the server: {e}"))
        }
    }

    /// 发一次请求，读到回答的正文以前。只跟着同一个网站里的跳转，免得把 key 带到别处。
    fn exchange(&self, ask: &Ask) -> Result<Reply, Fault> {
        let mut url = self.url.clone();
        for _ in 0..4 {
            let got = self.once(&url, ask);
            // 对方没有回答就是连不上。到时间了不算。
            match &got {
                Ok(_) => self.reached.store(true, Ordering::Relaxed),
                Err(Fault::Broken(_)) => self.reached.store(false, Ordering::Relaxed),
                Err(_) => {}
            }
            let reply = got?;
            if !matches!(reply.status, 301 | 302 | 303 | 307 | 308) {
                return Ok(reply);
            }
            self.redirected.store(true, Ordering::Release);
            let to = reply.header("location").and_then(|l| url.join(l).ok());
            let to = to.ok_or_else(|| {
                Fault::Status(
                    reply.status,
                    "the server redirects but does not say where".into(),
                )
            })?;
            if !matches!(reply.status, 307 | 308) || to.origin() != url.origin() {
                let why = format!(
                    "this URL has moved to {}; change the URL in the settings and try again",
                    show(&to)
                );
                return Err(Fault::Status(reply.status, why));
            }
            url = to;
        }
        Err(Fault::Status(310, "the server keeps redirecting".into()))
    }

    fn once(&self, url: &Url, ask: &Ask) -> Result<Reply, Fault> {
        self.once_guarded(url, ask, || Ok(()))
    }

    fn once_guarded(
        &self,
        url: &Url,
        ask: &Ask,
        guard: impl FnOnce() -> Result<(), Fault>,
    ) -> Result<Reply, Fault> {
        let (stream, held) = self.connect(url, ask)?;
        let mut from = BufReader::new(stream);
        let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
        let path = &url[url::Position::BeforePath..url::Position::AfterQuery];
        let mut head = format!(
            "{} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n",
            ask.method
        );
        let mut set = vec![(
            "User-Agent".to_string(),
            format!("xloom/{}", env!("CARGO_PKG_VERSION")),
        )];
        let accept = if ask.method == "GET" {
            "text/event-stream"
        } else {
            "application/json, text/event-stream"
        };
        set.push(("Accept".into(), accept.into()));
        if let Some(body) = &ask.body {
            set.push(("Content-Type".into(), "application/json".into()));
            set.push(("Content-Length".into(), body.len().to_string()));
        }
        set.extend(ask.headers.iter().cloned());
        // 用户写的和协议要求的重名时，以协议的为准。
        let extra = self
            .headers
            .iter()
            .filter(|(k, _)| !set.iter().any(|(s, _)| s.eq_ignore_ascii_case(k)));
        let extra: Vec<_> = extra.cloned().collect();
        for (k, v) in set.iter().chain(&extra) {
            head += &format!("{k}: {v}\r\n");
        }
        head += "\r\n";
        head += ask.body.as_deref().unwrap_or("");
        let to = from.get_mut();
        guard()?;
        to.write_all(head.as_bytes())
            .and_then(|()| to.flush())
            .map_err(|e| self.cut(e, ask.until))?;
        let (status, headers) = read_head(&mut from).map_err(|e| self.cut(e, ask.until))?;
        let find = |name: &str| {
            headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v)
        };
        let how = if matches!(status, 204 | 304) {
            Framing::Length(0)
        } else if find("transfer-encoding")
            .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
        {
            Framing::Chunked {
                left: 0,
                first: true,
            }
        } else if let Some(n) = find("content-length").and_then(|v| v.trim().parse().ok()) {
            Framing::Length(n)
        } else {
            Framing::Close
        };
        Ok(Reply {
            status,
            headers,
            body: Body {
                from,
                how,
                _held: held,
            },
        })
    }

    fn connect(&self, url: &Url, ask: &Ask) -> Result<(Box<dyn Stream>, Held), Fault> {
        let broken = |e: String| Fault::Broken(e);
        let host = url.host_str().unwrap_or("").trim_matches(['[', ']']);
        let port = url.port_or_known_default().unwrap_or(443);
        let local = url.host().is_some_and(|h| is_local(&h));
        // 每次都重新看，用户中途开关代理也能跟上。本机的服务不走代理。
        let proxy = if local {
            None
        } else {
            let setup = self
                .fake
                .as_ref()
                .map_or_else(Setup::system, |f| f.0.clone());
            setup.route(host).map_err(broken)?
        };
        let (to, at) = proxy
            .as_ref()
            .map_or((host, port), |p| (p.host.as_str(), p.port));
        let tcp = dial(to, at, ask.until).map_err(|f| match (f, &proxy) {
            (Fault::Broken(e), Some(_)) => Fault::Broken(format!("a system proxy is set, but {e}")),
            (f, _) => f,
        })?;
        let held = self.sockets.hold(&tcp, ask.last)?;
        let _ = tcp.set_nodelay(true);
        #[cfg(windows)]
        if ask.until.is_some() {
            tcp.set_nonblocking(true)
                .map_err(|e| self.cut(e, ask.until))?;
        }
        let mut timed = Timed {
            tcp,
            until: ask.until,
            #[cfg(windows)]
            stop: (!ask.last).then(|| self.sockets.clone()),
        };
        if let Some(proxy) = &proxy {
            let place = if host.contains(':') {
                format!("[{host}]:{port}")
            } else {
                format!("{host}:{port}")
            };
            let login = proxy
                .login
                .as_ref()
                .map(|l| format!("Proxy-Authorization: {l}\r\n"))
                .unwrap_or_default();
            let head = format!("CONNECT {place} HTTP/1.1\r\nHost: {place}\r\n{login}\r\n");
            timed
                .write_all(head.as_bytes())
                .map_err(|e| self.cut(e, ask.until))?;
            // 一个字节一个字节地读，不多读后面加密的内容。
            let (status, _) = read_head(&mut BufReader::with_capacity(1, &mut timed))
                .map_err(|e| self.cut(e, ask.until))?;
            if !(200..300).contains(&status) {
                return Err(broken(format!(
                    "the system proxy cannot connect to {host} ({status})"
                )));
            }
        }
        if url.scheme() == "http" {
            return Ok((Box::new(timed), held));
        }
        let mut tls = TlsConnector::builder();
        tls.min_protocol_version(Some(Protocol::Tlsv12));
        if let Some((_, Some(root))) = &self.fake {
            tls.add_root_certificate(root.clone());
        }
        let tls = tls
            .build()
            .map_err(|e| broken(format!("cannot prepare an encrypted connection: {e}")))?;
        match tls.connect(host, timed) {
            Ok(stream) => Ok((Box::new(stream), held)),
            Err(_) if self.sockets.is_closed() => Err(stopped()),
            Err(_) if ask.until.is_some_and(|t| Instant::now() >= t) => Err(Fault::Late),
            Err(native_tls::HandshakeError::Failure(e)) => Err(broken(format!(
                "cannot make an encrypted connection to {host}: {e}"
            ))),
            Err(_) => Err(broken(format!(
                "cannot make an encrypted connection to {host}"
            ))),
        }
    }
}

/// 断开连接，正在等它的线程马上返回。
fn cut_off(tcp: &TcpStream) {
    let _ = tcp.shutdown(Shutdown::Both);
    // Windows 上只断开还叫不醒正在读的线程，要取消它的读。
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket;
        // SAFETY: 句柄由 tcp 持有。取消的只有这个连接上的读写。
        unsafe {
            windows_sys::Win32::System::IO::CancelIoEx(tcp.as_raw_socket() as _, std::ptr::null())
        };
    }
}

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

/// 查地址可能会卡很久，放到别的线程，到时间就不等了。
fn dial(host: &str, port: u16, until: Option<Instant>) -> Result<TcpStream, Fault> {
    let until = until.unwrap_or_else(|| after(CONNECT));
    let left = || until.saturating_duration_since(Instant::now());
    let (give, take) = channel();
    let name = host.to_string();
    thread::spawn(move || {
        let _ = give.send((name.as_str(), port).to_socket_addrs().map(Vec::from_iter));
    });
    let all = match take.recv_timeout(left()) {
        Ok(Ok(all)) => all,
        Ok(Err(_)) => {
            return Err(Fault::Broken(format!(
                "cannot find {host}; check the URL and the network connection"
            )))
        }
        Err(_) => return Err(Fault::Late),
    };
    let mut why = format!("cannot find {host}");
    for at in all {
        let time = left().min(CONNECT);
        if time.is_zero() {
            return Err(Fault::Late);
        }
        match TcpStream::connect_timeout(&at, time) {
            Ok(tcp) => return Ok(tcp),
            Err(e) => why = format!("cannot connect to {host}:{port}: {e}"),
        }
    }
    Err(if left().is_zero() {
        Fault::Late
    } else {
        Fault::Broken(why)
    })
}

/// 每次读写都按剩下的时间来等。
struct Timed {
    tcp: TcpStream,
    until: Option<Instant>,
    #[cfg(windows)]
    stop: Option<Arc<Sockets>>,
}

impl Timed {
    // Windows 的套接字限时可能比调用截止早到。只等就绪，按同一截止
    // 复核空唤醒。实际读写只做一次，不凭系统错误码猜测调用已经到期。
    #[cfg(windows)]
    fn ready(&self, until: Instant, events: i16) -> io::Result<()> {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Networking::WinSock::{WSAGetLastError, WSAPoll, WSAPOLLFD};

        let mut fd = WSAPOLLFD {
            fd: self.tcp.as_raw_socket() as _,
            events,
            revents: 0,
        };
        loop {
            if self.stop.as_ref().is_some_and(|s| s.is_closed()) {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(late());
            }
            // CancelIoEx 不保证唤醒轮询，长调用也要及时看到 stop。
            let ms = left.as_nanos().div_ceil(1_000_000).min(50) as i32;
            // SAFETY: fd 是一个可写的描述符，轮询期间 self 持有套接字。
            let n = unsafe { WSAPoll(&mut fd, 1, ms) };
            if n < 0 {
                // SAFETY: 立即读取本线程上一次 Winsock 调用的错误。
                return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
            }
            if n > 0 {
                // 挂断或连接出错也会唤醒，由实际读写返回 EOF 或具体错误。
                return if Instant::now() < until {
                    Ok(())
                } else {
                    Err(late())
                };
            }
        }
    }

    fn left(&self) -> io::Result<Option<Duration>> {
        let left = self
            .until
            .map_or(IDLE, |t| t.saturating_duration_since(Instant::now()));
        if left.is_zero() {
            return Err(late());
        }
        Ok(Some(left))
    }
}

fn late() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "timed out")
}

/// 到时间以后，Linux 给的是 WouldBlock。加密库看到它会以为可以再试，所以都换成 TimedOut。
fn plain(e: io::Error) -> io::Error {
    if e.kind() == io::ErrorKind::WouldBlock {
        late()
    } else {
        e
    }
}

// 就绪后仍然无法读写时保留系统错误，避免 TLS 把它当成继续握手的信号。
#[cfg(windows)]
fn transport(e: io::Error) -> io::Error {
    if e.kind() == io::ErrorKind::WouldBlock {
        io::Error::other(e)
    } else {
        e
    }
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        #[cfg(windows)]
        if let Some(until) = self.until {
            if buf.is_empty() {
                return Ok(0);
            }
            self.ready(until, windows_sys::Win32::Networking::WinSock::POLLRDNORM)?;
            return self.tcp.read(buf).map_err(transport);
        }
        self.tcp.set_read_timeout(self.left()?)?;
        self.tcp.read(buf).map_err(plain)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        #[cfg(windows)]
        if let Some(until) = self.until {
            if buf.is_empty() {
                return Ok(0);
            }
            self.ready(until, windows_sys::Win32::Networking::WinSock::POLLWRNORM)?;
            return self.tcp.write(buf).map_err(transport);
        }
        self.tcp.set_write_timeout(self.left()?)?;
        self.tcp.write(buf).map_err(plain)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// 读一行，去掉结尾的换行。流结束了返回 `None`。
fn read_line(from: &mut impl BufRead, most: u64) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    from.by_ref().take(most + 1).read_until(b'\n', &mut line)?;
    if line.len() as u64 > most {
        return Err(bad("the content is too long"));
    }
    if line.pop_if(|b| *b == b'\n').is_none() {
        return Ok(None);
    }
    line.pop_if(|b| *b == b'\r');
    Ok(Some(String::from_utf8_lossy(&line).into_owned()))
}

type Head = (u16, Vec<(String, String)>);

fn read_head(from: &mut impl BufRead) -> io::Result<Head> {
    let cut = || {
        io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "disconnected without an answer",
        )
    };
    loop {
        let first = read_line(from, HEAD)?.ok_or_else(cut)?;
        let status = first
            .strip_prefix("HTTP/1.")
            .and_then(|l| l.split(' ').nth(1)?.parse::<u16>().ok())
            .ok_or_else(|| bad("the answer is not HTTP"))?;
        let mut headers = Vec::new();
        loop {
            let line = read_line(from, HEAD)?.ok_or_else(cut)?;
            if line.is_empty() {
                break;
            }
            if headers.len() > 200 {
                return Err(bad("the answer headers are too long"));
            }
            if let Some((k, v)) = line.split_once(':') {
                headers.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
        // 1xx 只是说“请继续”，真正的回答在后面。
        if status >= 200 {
            return Ok((status, headers));
        }
    }
}

struct Body {
    from: BufReader<Box<dyn Stream>>,
    how: Framing,
    _held: Held,
}

/// 正文到哪里结束。
enum Framing {
    Length(u64),
    Chunked { left: u64, first: bool },
    Close,
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let cut = || {
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "disconnected before all content was sent",
            )
        };
        if let Framing::Chunked {
            left: left @ 0,
            first,
        } = &mut self.how
        {
            if !*first {
                read_line(&mut self.from, 2)?.ok_or_else(cut)?;
            }
            *first = false;
            let size = read_line(&mut self.from, 1024)?.ok_or_else(cut)?;
            let size = size.split(';').next().unwrap_or("").trim();
            *left = u64::from_str_radix(size, 16).map_err(|_| bad("invalid chunk length"))?;
            if *left == 0 {
                self.how = Framing::Length(0);
            }
        }
        let left = match &mut self.how {
            Framing::Close => return self.from.read(buf),
            Framing::Length(left) | Framing::Chunked { left, .. } => left,
        };
        if *left == 0 || buf.is_empty() {
            return Ok(0);
        }
        let most = buf.len().min(usize::try_from(*left).unwrap_or(usize::MAX));
        match self.from.read(&mut buf[..most])? {
            0 => Err(cut()),
            n => {
                *left -= n as u64;
                Ok(n)
            }
        }
    }
}

fn read_all(from: &mut impl Read, most: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    from.take(most + 1).read_to_end(&mut out)?;
    if out.len() as u64 > most {
        return Err(bad("the content is too long"));
    }
    Ok(out)
}

/// 读下一个事件的内容。没有发完的事件不算。
fn event(from: &mut impl BufRead, place: &mut Place) -> io::Result<Option<String>> {
    let mut data: Option<String> = None;
    while let Some(line) = read_line(from, MAX as u64)? {
        if line.is_empty() {
            match data.take() {
                Some(data) => return Ok(Some(data)),
                None => continue,
            }
        }
        let (field, value) = line.split_once(':').unwrap_or((&line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "data" => match &mut data {
                Some(data) if data.len() + value.len() > MAX => {
                    return Err(bad("the content is too long"))
                }
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => data = Some(value.into()),
            },
            "id" if !value.contains(|c: char| c.is_control()) => {
                place.last = Some(value.into()).filter(|v: &String| !v.is_empty())
            }
            "retry" => {
                if let Ok(ms) = value.parse() {
                    place.retry = Duration::from_millis(ms).min(Duration::from_secs(60));
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_tls::{Identity, TlsAcceptor};
    use std::net::TcpListener;

    const CERT: &str = include_str!("../tests/tls/cert.pem");
    const KEY: &str = include_str!("../tests/tls/key.pem");

    /// 假的代理，后面直接是假的 https 网站。返回端口和代理收到的开头。
    fn proxy_and_site(allow: bool) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let keep = seen.clone();
        let id = Identity::from_pkcs8(CERT.as_bytes(), KEY.as_bytes()).unwrap();
        let tls = TlsAcceptor::new(id).unwrap();
        thread::spawn(move || {
            for mut tcp in listener.incoming().flatten() {
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    let mut one = [0];
                    tcp.read_exact(&mut one).unwrap();
                    head.push(one[0] as char);
                }
                keep.lock().unwrap().push(head);
                if !allow {
                    let _ = tcp.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n");
                    continue;
                }
                tcp.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                    .unwrap();
                let Ok(tls) = tls.accept(tcp) else { continue };
                let mut from = BufReader::new(tls);
                let mut size = 0;
                // 客户端不信任证书时会直接断开。
                while let Some(line) = read_line(&mut from, HEAD)
                    .ok()
                    .flatten()
                    .filter(|l| !l.is_empty())
                {
                    if let Some(n) = line.strip_prefix("Content-Length: ") {
                        size = n.parse().unwrap();
                    }
                }
                let mut body = vec![0; size];
                from.read_exact(&mut body).unwrap();
                let Ok(asked) = serde_json::from_slice::<Value>(&body) else {
                    continue;
                };
                let answer =
                    json!({"jsonrpc": "2.0", "id": asked["id"], "result": "加密的"}).to_string();
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", answer.len());
                from.get_mut()
                    .write_all((head + &answer).as_bytes())
                    .unwrap();
                let _ = from.get_mut().shutdown();
            }
        });
        (port, seen)
    }

    fn try_site(url: &str, proxy: String, root: bool) -> Result<Value, Fault> {
        let mut web = Web::new(url, &[], Inbox::new(channel().0)).unwrap();
        let setup = Setup {
            proxy: Some(proxy),
            skip: Vec::new(),
        };
        let other = Certificate::from_pem(CERT.as_bytes()).unwrap();
        web.fake = Some((setup, root.then_some(other)));
        web.ask(
            1,
            &json!({"jsonrpc": "2.0", "id": 1, "method": "x"}),
            &[],
            after(Duration::from_secs(10)),
        )
    }

    #[test]
    fn encrypted_and_through_the_proxy() {
        let (port, seen) = proxy_and_site(true);
        let got = try_site(
            "https://mcp.test/mcp",
            format!("http://me:pw@127.0.0.1:{port}"),
            true,
        )
        .unwrap();
        assert_eq!(got["result"], "加密的");
        let head = seen.lock().unwrap()[0].clone();
        assert!(
            head.starts_with("CONNECT mcp.test:443 HTTP/1.1\r\n"),
            "{head}"
        );
        assert!(
            head.contains("Proxy-Authorization: Basic bWU6cHc=\r\n"),
            "{head}"
        );
        // 证书不受信任，或者名字对不上，都不能连。
        for (url, root) in [
            ("https://mcp.test/mcp", false),
            ("https://other.test/mcp", true),
        ] {
            let why = try_site(url, format!("127.0.0.1:{port}"), root)
                .unwrap_err()
                .to_string();
            assert!(why.contains("cannot make an encrypted connection"), "{why}");
        }
        let (port, _) = proxy_and_site(false);
        let why = try_site("https://mcp.test/mcp", format!("127.0.0.1:{port}"), true)
            .unwrap_err()
            .to_string();
        assert!(
            why.contains("proxy cannot connect to mcp.test (407)"),
            "{why}"
        );
    }

    #[test]
    fn chunks_and_events() {
        let mut place = Place::default();
        let text = ": 说明\n\nid: 7\nretry: 90000\ndata: a\ndata:b\n\nevent: x\n\ndata\r\n\r\ndata: 没发完\n";
        let mut from = text.as_bytes();
        let mut next = || event(&mut from, &mut place).unwrap();
        assert_eq!(
            (next(), next(), next()),
            (Some("a\nb".into()), Some("".into()), None)
        );
        assert_eq!(
            (place.last.as_deref(), place.retry),
            (Some("7"), Duration::from_secs(60))
        );
        let body = |how, bytes: &'static [u8]| {
            let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
            let tcp = TcpStream::connect(tcp.local_addr().unwrap()).unwrap();
            let held = Arc::<Sockets>::default().hold(&tcp, false).ok().unwrap();
            let from: Box<dyn Stream> = Box::new(io::Cursor::new(bytes.to_vec()));
            let mut body = Body {
                from: BufReader::new(from),
                how,
                _held: held,
            };
            read_all(&mut body, 20).map_err(|e| e.kind())
        };
        let chunked = || Framing::Chunked {
            left: 0,
            first: true,
        };
        assert_eq!(
            body(chunked(), b"3;x=1\r\nabc\r\nA\r\n0123456789\r\n0\r\n\r\n"),
            Ok(b"abc0123456789".to_vec())
        );
        assert_eq!(
            body(chunked(), b"3\r\nab"),
            Err(io::ErrorKind::UnexpectedEof)
        );
        assert_eq!(
            body(chunked(), b"zz\r\nab"),
            Err(io::ErrorKind::InvalidData)
        );
        assert_eq!(body(Framing::Length(2), b"abc"), Ok(b"ab".to_vec()));
        assert_eq!(
            body(Framing::Length(4), b"abc"),
            Err(io::ErrorKind::UnexpectedEof)
        );
        assert_eq!(
            body(Framing::Close, &[b'a'; 21]),
            Err(io::ErrorKind::InvalidData)
        );
    }
}
