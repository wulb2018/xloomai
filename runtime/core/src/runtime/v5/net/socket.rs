//! WebSocket 客户端（net.md 第 6 节，RFC 6455）。每个连接在网络线程上有一组任务，线只和 `Shared` 打交道。
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use dial::{Ask, Job};
use hyper::body::Bytes;
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use std::collections::VecDeque;
use std::future::Future;
use std::task::Poll;
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::{mpsc, oneshot, Notify, OwnedMutexGuard};
use tokio::task::JoinSet;
use tokio::time::timeout;

/// 没读的超过这么多，就先不收下一条。
const HELD: usize = 1 << 20;
/// 每隔这么久问一次对方在不在。
const PULSE: Duration = Duration::from_secs(30);
/// 连着这么多次没有回答就算断了。
const MISSES: u32 = 2;
/// 道别最多等这么久。
const LINGER: Duration = Duration::from_secs(2);

const CONTINUE: u8 = 0;
const TEXT: u8 = 1;
const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

#[derive(Debug, PartialEq)]
pub(super) enum Message {
    Text(String),
    Bytes(Vec<u8>),
}
impl Message {
    fn len(&self) -> usize {
        match self {
            Self::Text(s) => s.len(),
            Self::Bytes(b) => b.len(),
        }
    }
}

/// 连接为什么没有了。
#[derive(Clone, Copy)]
enum End {
    /// 对方正常关了。
    Done,
    Broken,
    /// 一条消息太长。
    Large,
    /// 这边不要了。
    Left,
}

/// 读的一头遇到的结尾，和要告诉对方的代码。
struct Finish(End, Option<u16>);

#[derive(Default)]
struct State {
    ready: VecDeque<Message>,
    held: usize,
    end: Option<End>,
    writer_gone: bool,
    /// 要回答的 ping，只留最近一个。
    pong: Option<Vec<u8>>,
    ask: bool,
    misses: u32,
    /// 要说的道别，说完就不再发东西。
    bye: Option<Option<u16>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// 来了消息，或者结束了。
    arrived: Notify,
    /// 有地方放下一条了。
    room: Notify,
    /// 有 ping、pong、道别要发。
    control: Notify,
    left: Notify,
}

impl Shared {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
    fn say_bye(&self, code: Option<u16>) {
        self.state().bye.get_or_insert(code);
        self.control.notify_one()
    }
    fn end(&self, end: End) {
        self.state().end.get_or_insert(end);
        self.arrived.notify_one();
        self.room.notify_one()
    }
}

/// 要发的一条，发完了说一声。
type Outgoing = (Message, oneshot::Sender<()>);

/// reserve 得到的许可在接收端退出后仍可写入。退出必须和实际入队互斥，
/// 否则接收端已清空队列，迟到的请求会把自己的回执一直留在通道里。
struct Outbox {
    shared: Arc<Shared>,
    queue: mpsc::Receiver<Outgoing>,
}

impl Drop for Outbox {
    fn drop(&mut self) {
        // 先停止接纳，再由 queue 的析构释放所有尚未回答的请求。
        self.shared.state().writer_gone = true;
    }
}

pub(super) struct Socket {
    shared: Arc<Shared>,
    outgoing: mpsc::Sender<Outgoing>,
    reading: Arc<tokio::sync::Mutex<()>>,
}

/// 轮到谁读。拿着它时别的 `next` 进不来。
pub(super) struct Turn {
    shared: Arc<Shared>,
    _lock: OwnedMutexGuard<()>,
}
impl Turn {
    pub(super) fn put_back(self, message: Message) {
        let mut st = self.shared.state();
        st.held += message.len();
        st.ready.push_front(message);
    }
}

impl Socket {
    pub(super) fn stop(&self) {
        self.shared.end(End::Left);
        self.shared.left.notify_one()
    }
    /// 等下一条。另一个 `next` 正在等时为空。
    pub(super) async fn next(&self) -> Option<(Result<Option<Message>, Failure>, Turn)> {
        let turn = self.reading.clone().try_lock_owned().ok()?;
        let turn = Turn {
            shared: self.shared.clone(),
            _lock: turn,
        };
        loop {
            {
                let mut st = self.shared.state();
                if let Some(message) = st.ready.pop_front() {
                    st.held -= message.len();
                    if st.held <= HELD {
                        self.shared.room.notify_one()
                    }
                    return Some((Ok(Some(message)), turn));
                }
                let end = match st.end {
                    None => None,
                    Some(End::Done) => Some(Ok(None)),
                    Some(End::Large) => Some(Err(Failure::Large)),
                    Some(End::Broken | End::Left) => Some(Err(Failure::Closed)),
                };
                if let Some(end) = end {
                    return Some((end, turn));
                }
            }
            self.shared.arrived.notified().await
        }
    }
    /// 按先后一条一条发，交给系统以后返回。还没轮到时取消就不发，轮到以后总是发完。
    pub(super) async fn send(&self, message: Message) -> Result<(), Failure> {
        if message.len() > LIMIT {
            return Err(Failure::Large);
        }
        if self.shared.state().end.is_some() {
            return Err(Failure::Closed);
        }
        let place = self.outgoing.reserve().await.map_err(|_| Failure::Closed)?;
        let (tell, told) = oneshot::channel();
        {
            let state = self.shared.state();
            if state.end.is_some() || state.writer_gone {
                return Err(Failure::Closed);
            }
            place.send((message, tell));
        }
        told.await.map_err(|_| Failure::Closed)
    }
}

/// 连上，说好改用 WebSocket。`over` 在连接没有了的时候调用一次。
pub(super) async fn connect(
    mut req: Request,
    allow: &Allowed<'_>,
    over: impl FnOnce() + Send + 'static,
) -> Result<Socket, Failure> {
    if req.method != Method::GET {
        return Err(Failure::NotRead);
    }
    // 权限、key 的规则和 http、https 一样，端口也一样。
    let scheme = req.url.split_once("://").map(|(s, _)| s.len());
    let http = match scheme.map(|n| req.url.split_at(n)) {
        Some((s, rest)) if s.eq_ignore_ascii_case("ws") => format!("http{rest}"),
        Some((s, rest)) if s.eq_ignore_ascii_case("wss") => format!("https{rest}"),
        _ => {
            return Err(Failure::Bad(
                "expected an address that starts with wss:// or ws://".into(),
            ))
        }
    };
    let limit = req.timeout;
    let headers = std::mem::take(&mut req.headers);
    let admitted = allow.admit(&http, headers, limit).await;
    let Admitted { url, filled, .. } = admitted.map_err(|e| match e {
        Failure::Denied(_) => Failure::Denied(req.url.clone()),
        e => e,
    })?;
    let mut headers = filled.headers;
    // 除了子协议，别的都由宿主定。
    headers.retain(|(name, _)| {
        let name = name.to_ascii_lowercase();
        !name.starts_with("sec-websocket-") || name == "sec-websocket-protocol"
    });
    let offered = headers.iter().any(|(n, _)| is_protocol(n));
    let key = STANDARD.encode([random(), random()].concat());
    for (name, value) in [
        ("connection", "Upgrade"),
        ("upgrade", "websocket"),
        ("sec-websocket-version", "13"),
        ("sec-websocket-key", &key),
    ] {
        let value = header::HeaderValue::from_str(value).unwrap();
        headers.push((name.into(), value));
    }
    let ask = Ask {
        url: &url,
        method: &Method::GET,
        headers: &headers,
        body: Bytes::new(),
    };
    let upgraded = async {
        let (res, job) = ask.send(limit, allow.permit).await?;
        if !agreed(&res, &key, offered) {
            return Err(Failure::Refused);
        }
        let wire = hyper::upgrade::on(res).await;
        Ok((wire.map_err(|_| Failure::Closed)?, job))
    };
    let upgraded = timeout(limit, upgraded).await;
    let (wire, job) = upgraded.map_err(|_| Failure::Timeout)??;
    let shared = Arc::new(Shared::default());
    let (outgoing, queue) = mpsc::channel(1);
    let outbox = Outbox {
        shared: shared.clone(),
        queue,
    };
    allow.permit.check()?;
    let run = run(
        wire,
        shared.clone(),
        outbox,
        filled.secrets,
        job,
        over,
        allow.permit.clone(),
    );
    allow.permit.spawn(run);
    Ok(Socket {
        shared,
        outgoing,
        reading: Default::default(),
    })
}

fn is_protocol(name: &str) -> bool {
    name.eq_ignore_ascii_case("sec-websocket-protocol")
}

fn agreed<T>(res: &hyper::Response<T>, key: &str, offered: bool) -> bool {
    let get = |name: &str| res.headers().get(name)?.to_str().ok();
    let says = |name, want: &str| {
        let list = get(name).unwrap_or_default();
        list.split(',').any(|v| v.trim().eq_ignore_ascii_case(want))
    };
    let accept = sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
    res.status() == hyper::StatusCode::SWITCHING_PROTOCOLS
        && says("upgrade", "websocket")
        && says("connection", "upgrade")
        && get("sec-websocket-accept").map(str::trim) == Some(&STANDARD.encode(accept))
        // 没有提出过扩展，对方就不能用。
        && get("sec-websocket-extensions").is_none()
        && (offered || get("sec-websocket-protocol").is_none())
}

fn random() -> [u8; 8] {
    x_native::random_system_seed().to_le_bytes()
}

async fn run(
    wire: Upgraded,
    shared: Arc<Shared>,
    outbox: Outbox,
    secrets: Vec<x_keys::Secret>,
    _job: Job,
    over: impl FnOnce(),
    permit: Arc<Permit>,
) {
    let (from, to) = tokio::io::split(TokioIo::new(wire));
    let (tell, told) = oneshot::channel();
    let own = shared.clone();
    let mut reader = permit.spawn(async move {
        let mut from = tokio::io::BufReader::new(from);
        let _ = tell.send(read(&mut from, &own, &secrets).await);
        // 剩下的收完丢掉。没收完就断开，对方可能看不到道别。
        let _ = tokio::io::copy(&mut from, &mut tokio::io::sink()).await;
    });
    let mut writer = permit.spawn(write(to, outbox));
    let mut first = JoinSet::new();
    first.spawn(async { told.await.unwrap_or(Finish(End::Broken, None)) });
    let own = shared.clone();
    first.spawn(async move { pulse(&own).await });
    let own = shared.clone();
    first.spawn(async move {
        own.left.notified().await;
        Finish(End::Left, Some(1000))
    });
    let first = first.join_next().await.and_then(Result::ok);
    let Finish(end, code) = first.unwrap_or(Finish(End::Broken, None));
    shared.end(end);
    over();
    if code.is_some() || matches!(end, End::Done) {
        shared.say_bye(code);
        // 说完等对方关掉，不能一直等。
        let _ = timeout(LINGER, async {
            let _ = (&mut writer).await;
            let _ = (&mut reader).await;
        })
        .await;
    }
    writer.abort();
    reader.abort()
}

/// 问对方在不在。
async fn pulse(shared: &Shared) -> Finish {
    loop {
        tokio::time::sleep(PULSE).await;
        let mut st = shared.state();
        // 攒得太多、先不收的时候看不到回答。
        if st.held > HELD {
            st.misses = 0;
            continue;
        }
        if st.misses >= MISSES {
            return Finish(End::Broken, None);
        }
        st.misses += 1;
        st.ask = true;
        drop(st);
        shared.control.notify_one()
    }
}

async fn write(mut to: WriteHalf<TokioIo<Upgraded>>, mut outbox: Outbox) {
    let shared = &outbox.shared;
    loop {
        let (ask, pong, bye) = {
            let mut st = shared.state();
            (std::mem::take(&mut st.ask), st.pong.take(), st.bye)
        };
        let sent = async {
            if let Some(data) = pong {
                to.write_all(&frame(PONG, &data)).await?
            }
            if let Some(code) = bye {
                let code = code.map(u16::to_be_bytes);
                let code = code.as_ref().map_or(&[][..], |c| c);
                to.write_all(&frame(CLOSE, code)).await?;
                to.shutdown().await?
            } else if ask {
                to.write_all(&frame(PING, &[])).await?
            }
            to.flush().await
        };
        if sent.await.is_err() || bye.is_some() {
            break;
        }
        // 有要紧的先发要紧的，不然等下一条。
        let next = {
            let mut control = std::pin::pin!(shared.control.notified());
            std::future::poll_fn(|cx| {
                if control.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(None);
                }
                outbox.queue.poll_recv(cx).map(Some)
            })
            .await
        };
        let (message, told) = match next {
            None => continue,
            Some(Some(next)) => next,
            // 程序那头没有了，接着等道别。
            Some(None) => {
                shared.control.notified().await;
                continue;
            }
        };
        if shared.state().end.is_some() {
            // 已排队但还没开始写。丢弃回执，让等待者收到 closed。
            continue;
        }
        let data = match message {
            Message::Text(s) => frame(TEXT, s.as_bytes()),
            Message::Bytes(b) => frame(BINARY, &b),
        };
        if to.write_all(&data).await.is_err() || to.flush().await.is_err() {
            break;
        }
        let _ = told.send(());
    }
}

/// 客户端发的都要用一个随机数打乱。
fn frame(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 14);
    out.push(0x80 | kind);
    match data.len() {
        n @ ..126 => out.push(0x80 | n as u8),
        n @ ..65536 => {
            out.push(0x80 | 126);
            out.extend((n as u16).to_be_bytes())
        }
        n => {
            out.push(0x80 | 127);
            out.extend((n as u64).to_be_bytes())
        }
    }
    let mask = &random()[..4];
    out.extend(mask);
    out.extend(data.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
    out
}

async fn read(
    from: &mut tokio::io::BufReader<ReadHalf<TokioIo<Upgraded>>>,
    shared: &Shared,
    secrets: &[x_keys::Secret],
) -> Finish {
    // 分成几段来的一条，收到一半。
    let mut part: Option<(u8, Vec<u8>)> = None;
    let bad = Finish(End::Broken, Some(1002));
    loop {
        while part.is_none() && {
            let st = shared.state();
            st.held > HELD && st.end.is_none()
        } {
            shared.room.notified().await
        }
        let mut head = [0; 2];
        if from.read_exact(&mut head).await.is_err() {
            return Finish(End::Broken, None);
        }
        let (last, kind) = (head[0] & 0x80 != 0, head[0] & 0x0f);
        let control = kind >= CLOSE;
        // 保留的位、打乱过的、分段的控制消息，都不合规矩。
        if head[0] & 0x70 != 0 || head[1] & 0x80 != 0 || (control && (!last || head[1] > 125)) {
            return bad;
        }
        let len = match head[1] {
            126 => from.read_u16().await.map(u64::from),
            127 => from.read_u64().await,
            n => Ok(n.into()),
        };
        let Ok(len) = len else {
            return Finish(End::Broken, None);
        };
        let have = part.as_ref().map_or(0, |(_, data)| data.len());
        if !control && len > (LIMIT - have) as u64 {
            return Finish(End::Large, Some(1009));
        }
        let mut data = match kind {
            CONTINUE | TEXT | BINARY if (kind == CONTINUE) != part.is_some() => return bad,
            CONTINUE => part.take().unwrap(),
            TEXT | BINARY | CLOSE | PING | PONG => (kind, vec![]),
            _ => return bad,
        };
        // 对方说要发多少不算数，收到多少才占多少内存。
        let got = from.take(len).read_to_end(&mut data.1).await;
        if !got.is_ok_and(|n| n as u64 == len) {
            return Finish(End::Broken, None);
        }
        shared.state().misses = 0;
        let (kind, mut data) = data;
        match kind {
            PING => {
                shared.state().pong = Some(data);
                shared.control.notify_one()
            }
            PONG => {}
            CLOSE => return farewell(&data),
            _ if !last => part = Some((kind, data)),
            _ => {
                for secret in secrets {
                    secret::hide_bytes(&mut data, secret.expose().as_bytes())
                }
                let message = if kind == BINARY {
                    Message::Bytes(data)
                } else {
                    let Ok(text) = String::from_utf8(data) else {
                        return Finish(End::Broken, Some(1007));
                    };
                    Message::Text(text)
                };
                let mut st = shared.state();
                // 这边已经不要了。
                if st.end.is_none() {
                    st.held += message.len();
                    st.ready.push_back(message)
                }
                drop(st);
                shared.arrived.notify_one()
            }
        }
    }
}

/// 对方道别。说了是因为出错才关的，不算正常关。
fn farewell(data: &[u8]) -> Finish {
    match data {
        [] => Finish(End::Done, None),
        [a, b, why @ ..] => {
            let code = u16::from_be_bytes([*a, *b]);
            match code {
                _ if std::str::from_utf8(why).is_err() => Finish(End::Broken, Some(1007)),
                1000 | 1001 => Finish(End::Done, Some(code)),
                1002..=1003 | 1007..=1014 | 3000..=4999 => Finish(End::Broken, Some(code)),
                _ => Finish(End::Broken, Some(1002)),
            }
        }
        _ => Finish(End::Broken, Some(1002)),
    }
}

/// 只用来核对对方的回答，不用在要保密的地方。
pub(in crate::runtime::v5) fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut data = data.to_vec();
    let bits = data.len() as u64 * 8;
    data.push(0x80);
    data.resize((data.len() + 8).next_multiple_of(64) - 8, 0);
    data.extend(bits.to_be_bytes());
    for block in data.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (w, b) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *w = u32::from_be_bytes(*b)
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1)
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5A827999),
                20..40 => (b ^ c ^ d, 0x6ED9EBA1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let next = a.rotate_left(5).wrapping_add(f).wrapping_add(e);
            let next = next.wrapping_add(k).wrapping_add(*w);
            (a, b, c, d, e) = (next, a, b.rotate_left(30), c, d)
        }
        for (h, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *h = h.wrapping_add(v)
        }
    }
    let mut out = [0; 20];
    for (o, h) in out.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        *o = h.to_be_bytes()
    }
    out
}
