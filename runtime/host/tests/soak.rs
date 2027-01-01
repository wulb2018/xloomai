//! 长跑测试：同一件事反复做，看宿主占的内存、句柄、线程会不会一直涨。平时不跑，约两分钟：
//!
//! ```powershell
//! cargo build --workspace
//! cargo test -p xhost --test soak -- --ignored --nocapture long_run
//! ```
//!
//! 每一种在自己的宿主进程里跑，最多同时 4 个。先热身，再跑一段时间，隔一会儿量一次；
//! 后一半的中位数比前一半多出太多就算失败。只跑几种：环境变量 `SOAK_ONLY` 写名字的一部分，用逗号隔开；
//! `SOAK_SECONDS` 是热身以后跑几秒，默认 10。
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const JOBS: usize = 4;
const WARM: Duration = Duration::from_secs(3);
/// 这一种留下的内容每次大小不同，内存要二十来秒才稳定，所以排在最前面，热身也长。
const SLOW: &str = "增删到一半被取消";
/// 换到两千多次以后内存才稳定。
const SWAPS: &str = "一边问一边换插件";
/// 开到五百来个连接以后内存才稳定。
const TALK: &str = "双方随时说话";
/// 每次只留下几十字节时，跑十秒看不出来，所以多跑一会儿（需求单 107）。内存分配器偶尔一次多要几百 KB，
/// 比前后两半会误报，所以分成小段，看是不是每一段都在涨。
const RENEW: [&str; 2] = ["宿主换版本", "自己换版本"];
const PARTS: usize = 16;
/// 对照 107 里每次约 40 字节的增长，按次数判断，不依赖机器速度和跑多久。
const BYTES_PER_SWAP: f64 = 16.0;
const JUMP: u64 = 4 << 20;
const GAP: Duration = Duration::from_millis(200);
/// 后一半比前一半最多多出这么多。内存是字节。
const SPARE: Usage = Usage {
    memory: 1 << 20,
    handles: 4,
    threads: 2,
};

#[derive(Clone, Copy, Default)]
struct Usage {
    memory: u64,
    handles: u64,
    threads: u64,
}

#[cfg(windows)]
fn usage(child: &Child) -> Usage {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        sizes: [usize; 9],
    }
    #[repr(C)]
    struct Entry {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        file: [u16; 260],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn K32GetProcessMemoryInfo(process: *mut c_void, out: *mut Memory, size: u32) -> i32;
        fn GetProcessHandleCount(process: *mut c_void, out: *mut u32) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
        fn Process32FirstW(snapshot: *mut c_void, entry: *mut Entry) -> i32;
        fn Process32NextW(snapshot: *mut c_void, entry: *mut Entry) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    let process = child.as_raw_handle();
    let mut memory = Memory {
        size: size_of::<Memory>() as u32,
        ..Default::default()
    };
    let (mut handles, mut threads) = (0, 0);
    // SAFETY: 句柄来自还没有回收的子进程；结构的大小照实填写。
    unsafe {
        assert_ne!(
            K32GetProcessMemoryInfo(process, &mut memory, memory.size),
            0
        );
        assert_ne!(GetProcessHandleCount(process, &mut handles), 0);
        let snapshot = CreateToolhelp32Snapshot(2, 0);
        let mut e: Entry = std::mem::zeroed();
        e.size = size_of::<Entry>() as u32;
        let mut more = Process32FirstW(snapshot, &mut e);
        while more != 0 {
            if e.pid == child.id() {
                threads = e.threads;
            }
            more = Process32NextW(snapshot, &mut e);
        }
        CloseHandle(snapshot);
    }
    Usage {
        memory: memory.sizes[8] as u64,
        handles: handles.into(),
        threads: threads.into(),
    }
}

#[cfg(target_os = "linux")]
fn usage(child: &Child) -> Usage {
    let dir = PathBuf::from(format!("/proc/{}", child.id()));
    let status = std::fs::read_to_string(dir.join("status")).unwrap();
    let field = |name: &str| -> u64 {
        let line = status.lines().find_map(|l| l.strip_prefix(name)).unwrap();
        line.split_whitespace().next().unwrap().parse().unwrap()
    };
    Usage {
        memory: field("RssAnon:") << 10,
        handles: std::fs::read_dir(dir.join("fd")).unwrap().count() as u64,
        threads: field("Threads:"),
    }
}

/// 一个子进程，一行一行地说话。
struct Host {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    /// 标准错误的最后几行，做不下去时才显示。
    said: Arc<Mutex<VecDeque<String>>>,
    last: u64,
}

impl Host {
    fn start(cmd: &mut Command) -> Self {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let said = Arc::new(Mutex::new(VecDeque::new()));
        let (lines, keep) = (BufReader::new(child.stderr.take().unwrap()), said.clone());
        std::thread::spawn(move || {
            for line in lines.lines().map_while(Result::ok) {
                let mut keep = keep.lock().unwrap();
                keep.push_back(line);
                if keep.len() > 10 {
                    keep.pop_front();
                }
            }
        });
        Self {
            said,
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            last: 0,
        }
    }
    fn control(args: &[&str], image: &Path) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_xhost"));
        Self::start(cmd.arg("--control").args(args).arg(image))
    }
    fn write(&mut self, line: &str) {
        writeln!(self.input, "{line}").unwrap();
        self.input.flush().unwrap();
    }
    fn read(&mut self) -> String {
        let mut line = String::new();
        assert_ne!(self.output.read_line(&mut line).unwrap(), 0, "宿主提前退出");
        line
    }
    fn send(&mut self, op: &str, mut body: Value) -> u64 {
        self.last += 1;
        body["id"] = self.last.into();
        body["op"] = op.into();
        self.write(&body.to_string());
        self.last
    }
    fn answer(&mut self, id: u64) -> Result<Value, String> {
        loop {
            let m: Value = serde_json::from_str(&self.read()).unwrap();
            assert_ne!(m["event"], "fault", "断线：{m}");
            if m["id"] == id {
                return match m.get("error") {
                    Some(e) => Err(e.as_str().unwrap().to_owned()),
                    None => Ok(m["ok"].clone()),
                };
            }
        }
    }
    fn call(&mut self, strand: &str, tool: &str, args: Value) -> Value {
        let id = self.send(
            "call",
            json!({"strand": format!("soak.{strand}"), "tool": tool, "args": args}),
        );
        self.answer(id).unwrap_or_else(|e| panic!("{tool}：{e}"))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if std::thread::panicking() {
            for line in self.said.lock().unwrap().iter() {
                eprintln!("  宿主：{line}");
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const BODY: &str = "好";
/// `/live` 一次给几件事。
const NEWS: usize = 5;

/// 不断回答的本机服务：`/live` 一件一件地给，WebSocket 原样说回去，别的一次给完。
fn serve(listener: TcpListener) {
    fn talk(mut s: TcpStream) -> std::io::Result<()> {
        let body = BODY.repeat(500);
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
        let (mut got, mut buf) = (Vec::new(), [0; 4096]);
        loop {
            while let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                let asked: Vec<_> = got.drain(..end + 4).collect();
                let asked = String::from_utf8_lossy(&asked).into_owned();
                if let Some(key) = header(&asked, "sec-websocket-key") {
                    return echo(s, got, key);
                }
                if asked.starts_with("GET /live ") {
                    s.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")?;
                    let part = format!("data: {}\n\n", BODY.repeat(50));
                    for _ in 0..NEWS {
                        write!(s, "{:x}\r\n{part}\r\n", part.len())?;
                    }
                    s.write_all(b"0\r\n\r\n")?;
                    continue;
                }
                s.write_all(head.as_bytes())?;
                s.write_all(body.as_bytes())?;
            }
            match s.read(&mut buf)? {
                0 => return Ok(()),
                n => got.extend_from_slice(&buf[..n]),
            }
        }
    }
    for s in listener.incoming().flatten() {
        std::thread::spawn(|| talk(s));
    }
}

fn header<'a>(asked: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = asked.lines().filter_map(|l| l.split_once(':'));
    let hit = lines.find(|(k, _)| k.eq_ignore_ascii_case(name));
    hit.map(|(_, v)| v.trim())
}

/// 答应改用 WebSocket，收到什么就发回什么，对方道别为止。
fn echo(mut s: TcpStream, mut got: Vec<u8>, key: &str) -> std::io::Result<()> {
    use base64::prelude::{Engine, BASE64_STANDARD};
    s.set_nodelay(true)?;
    let sum = sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
    let yes = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade";
    let accept = BASE64_STANDARD.encode(sum);
    write!(s, "{yes}\r\nSec-WebSocket-Accept: {accept}\r\n\r\n")?;
    let mut buf = [0; 4096];
    loop {
        while let Some((kind, body, used)) = frame(&got) {
            got.drain(..used);
            // 问在不在的，回答在。
            let kind = if kind == 9 { 10 } else { kind };
            assert!(body.len() < 126, "这里只发短的");
            let mut out = vec![0x80 | kind, body.len() as u8];
            out.extend(body);
            s.write_all(&out)?;
            if kind == 8 {
                return Ok(());
            }
        }
        match s.read(&mut buf)? {
            0 => return Ok(()),
            n => got.extend_from_slice(&buf[..n]),
        }
    }
}

/// 开头的一帧：种类、内容、一共几个字节。没有收完时为空。
fn frame(b: &[u8]) -> Option<(u8, Vec<u8>, usize)> {
    let len = usize::from(b.get(1)? & 127);
    let mask = b.get(2..6)?;
    let body = b.get(6..6 + len)?;
    let plain = body.iter().zip(mask.iter().cycle()).map(|(a, m)| a ^ m);
    Some((b[0] & 15, plain.collect(), 6 + len))
}

/// WebSocket 握手规定用它。
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut all = data.to_vec();
    all.push(0x80);
    while all.len() % 64 != 56 {
        all.push(0)
    }
    all.extend((data.len() as u64 * 8).to_be_bytes());
    for block in all.chunks(64) {
        let mut w = [0u32; 80];
        for (w, b) in w.iter_mut().zip(block.chunks(4)) {
            *w = u32::from_be_bytes(b.try_into().unwrap())
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1)
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => ((b & c) | (!b & d), 0x5A827999),
                1 => (b ^ c ^ d, 0x6ED9EBA1),
                2 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let sum = [f, e, k, *w]
                .into_iter()
                .fold(a.rotate_left(5), u32::wrapping_add);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, sum);
        }
        for (h, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *h = h.wrapping_add(v)
        }
    }
    let mut out = [0; 20];
    for (o, h) in out.chunks_mut(4).zip(h) {
        o.copy_from_slice(&h.to_be_bytes())
    }
    out
}

/// 做一轮，返回做了几遍。
type Round = Box<dyn FnMut(&mut Host) -> u64>;

/// 只调用一个工具，结果要和 `want` 一样。
fn tool(strand: &'static str, name: &'static str, args: Value, want: Value) -> Round {
    let n = args["n"].as_u64().unwrap();
    Box::new(move |h| {
        let got = h.call(strand, name, args.clone());
        assert!(want.is_null() || got == want, "{name} 得到 {got}");
        n
    })
}

struct Lab {
    images: PathBuf,
    files: PathBuf,
    port: u16,
}

const NAMES: [&str; 22] = [
    SLOW,
    RENEW[0],
    RENEW[1],
    "换文字",
    "放进列表再拿出来",
    "盖掉映射的同一个键",
    "换列表",
    "循环里的临时值",
    "常驻工具在等，别的换字段",
    "编码再解码",
    "做了又撤",
    "几件事同时做",
    "等到时限",
    "织入再拆出",
    "发网络请求",
    "读写文件",
    "运行小程序",
    "边收边读",
    TALK,
    "插件装上再拆",
    "挨个问插件",
    SWAPS,
];

/// 每个新连接关掉以后，系统还要留着端口一两分钟。做得太快会占满这台电脑的临时端口，
/// 别的程序也连不上网，所以每秒最多一百个。`round` 一次开五个。
fn slowly(mut round: Round) -> Round {
    Box::new(move |h| {
        std::thread::sleep(Duration::from_millis(50));
        round(h)
    })
}

impl Lab {
    fn image(&self, strand: &str) -> PathBuf {
        self.images.join(format!("soak.{strand}.xs"))
    }
    fn open(&self, name: &str) -> (Host, Round) {
        let notes = |round| (Host::control(&[], &self.image("Notes")), round);
        let simple = |t, n: u64, want| notes(tool("Notes", t, json!({"n": n}), want));
        match name {
            "换文字" => simple("lines", 1000, Value::Null),
            "放进列表再拿出来" => simple("queued", 1000, Value::Null),
            "盖掉映射的同一个键" => simple("same_key", 1000, Value::Null),
            "换列表" => simple("lists", 1000, Value::Null),
            "循环里的临时值" => simple("temps", 100_000, json!(200_000)),
            "编码再解码" => simple("coded", 200, json!(0)),
            "做了又撤" => simple("undone", 200, json!(0)),
            "几件事同时做" => simple("together_all", 100, Value::Null),
            "等到时限" => simple("late", 20, json!(20)),
            "常驻工具在等，别的换字段" => {
                let (mut h, round) = simple("lines", 1000, Value::Null);
                h.send(
                    "call",
                    json!({"strand": "soak.Notes", "tool": "resident", "args": {}}),
                );
                (h, round)
            }
            SLOW => {
                let mut ms = 0;
                notes(Box::new(move |h| {
                    ms = ms % 7 + 1;
                    let body = json!({"strand": "soak.Notes", "tool": "churn", "args": {}, "limit_ms": ms});
                    let id = h.send("call", body);
                    let e = h.answer(id).unwrap_err();
                    assert!(e.contains("cancelled"), "{e}");
                    assert_eq!(h.call("Notes", "broken", json!({})), 0, "内容坏了");
                    1
                }))
            }
            "织入再拆出" => {
                let mut cmd = Command::new(std::env::current_exe().unwrap());
                cmd.args(["--ignored", "--exact", "--nocapture", "come_and_go"])
                    .env("SOAK_IMAGE", self.image("Leaf"));
                let round = |h: &mut Host| {
                    h.write("5");
                    while !h.read().trim_end().ends_with("做完") {}
                    5
                };
                (Host::start(&mut cmd), Box::new(round))
            }
            "宿主换版本" | "自己换版本" => {
                let image = self.image("Leaf");
                let dir = self.images.to_str().unwrap();
                let h = Host::control(&["--allow-reweave", dir], &image);
                let by_host = name == "宿主换版本";
                let mut times = 0;
                let round = move |h: &mut Host| {
                    if by_host {
                        let id = h.send("replace", json!({"images": [image]}));
                        h.answer(id).unwrap();
                    } else {
                        let args = json!({"path": "soak.Leaf.xs"});
                        assert_eq!(h.call("Leaf", "renew", args), true);
                    }
                    times += 1;
                    assert_eq!(h.call("Leaf", "count", json!({})), times, "keep 没有交接");
                    1
                };
                (h, Box::new(round))
            }
            "发网络请求" => {
                let at = format!("127.0.0.1:{}", self.port);
                let args = json!({"url": format!("http://{at}"), "n": 5});
                let h = Host::control(&["--allow-net", &at], &self.image("Web"));
                let want = json!({"ok": 5 * BODY.len() * 500});
                (h, slowly(tool("Web", "fetch", args, want)))
            }
            "边收边读" | TALK => {
                let at = format!("127.0.0.1:{}", self.port);
                let h = Host::control(&["--allow-net", &at], &self.image("Talk"));
                let round: Round = if name == "边收边读" {
                    let args = json!({"url": format!("http://{at}/live"), "n": 5});
                    Box::new(move |h| {
                        let got = h.call("Talk", "listen", args.clone());
                        // 两次收到完，三次收到一块就走。
                        let least = 2 * NEWS as u64 + 3;
                        assert!(got["ok"].as_u64().is_some_and(|n| n >= least), "{got}");
                        5
                    })
                } else {
                    let args = json!({"url": format!("ws://{at}/"), "n": 5});
                    tool("Talk", "chat", args, json!({"ok": 0}))
                };
                (h, slowly(round))
            }
            "插件装上再拆" | "挨个问插件" | SWAPS => {
                let allow = format!("soak.App={}", self.images.display());
                let mut h = Host::control(&["--allow-insert", &allow], &self.image("App"));
                let install = json!({"path": "soak.PlugA.xs"});
                let remove = json!({"name": "soak.PlugA"});
                if name == "插件装上再拆" {
                    let round = move |h: &mut Host| {
                        assert_eq!(h.call("App", "install", install.clone()), true);
                        assert_eq!(h.call("App", "ask", json!({"n": 1})), 1);
                        assert_eq!(h.call("App", "remove", remove.clone()), true);
                        1
                    };
                    return (h, Box::new(round));
                }
                for plug in ["soak.PlugA.xs", "soak.PlugB.xs"] {
                    assert_eq!(h.call("App", "install", json!({"path": plug})), true);
                }
                if name == "挨个问插件" {
                    let want = json!(2000);
                    return (h, tool("App", "ask", json!({"n": 1000}), want));
                }
                let resident = json!({"strand": "soak.App", "tool": "resident", "args": {}});
                h.send("call", resident);
                let renew = json!({"name": "soak.PlugA", "path": "soak.PlugA.xs"});
                let round = move |h: &mut Host| {
                    assert_eq!(h.call("App", "renew", renew.clone()), true);
                    1
                };
                (h, Box::new(round))
            }
            "读写文件" => {
                let allow = ["--allow-write", "soak.Files.box"];
                let allow = format!("{}={}", allow[1], self.files.display());
                let h = Host::control(&["--allow-write", &allow], &self.image("Files"));
                (h, tool("Files", "pass", json!({"n": 5}), json!(0)))
            }
            "运行小程序" => {
                let allow = format!("soak.Runs.prog={}", env!("CARGO_BIN_EXE_xhost"));
                let h = Host::control(&["--allow-program", &allow], &self.image("Runs"));
                (h, tool("Runs", "pass", json!({"n": 1}), json!(0)))
            }
            _ => unreachable!(),
        }
    }

    fn run(&self, name: &str, run: Duration) -> Report {
        let (mut h, mut round) = self.open(name);
        let start = Instant::now();
        let strict = RENEW.contains(&name);
        let warm = match name {
            SLOW => WARM * 8,
            SWAPS | TALK => WARM * 5,
            _ if strict => WARM * 5,
            _ => WARM,
        };
        let run = if strict { run * 4 } else { run };
        let (mut samples, mut count, mut next) = (Vec::new(), 0, warm);
        let mut swaps = Vec::new();
        while start.elapsed() < warm + run {
            let n = round(&mut h);
            if start.elapsed() >= next {
                next = start.elapsed() + GAP;
                samples.push(usage(&h.child));
                if strict {
                    swaps.push(count);
                }
            }
            if !samples.is_empty() {
                count += n;
            }
        }
        assert!(
            samples.len() >= 8,
            "{name} 太慢，只量了 {} 次",
            samples.len()
        );
        let (a, b) = samples.split_at(samples.len() / 2);
        Report {
            count,
            first: middle(a),
            second: middle(b),
            steady: strict.then(|| steady(&samples, &swaps)),
        }
    }
}

struct Report {
    count: u64,
    first: Usage,
    second: Usage,
    /// 见 [`steady`]，只有 [`RENEW`] 看它。
    steady: Option<f64>,
}

impl Report {
    fn grows(&self) -> bool {
        let over = |f: fn(&Usage) -> u64| f(&self.second) > f(&self.first) + f(&SPARE);
        let memory = match self.steady {
            // 隔一阵才涨一大截的，小段里看不出来。
            Some(rate) => rate > BYTES_PER_SWAP || self.second.memory > self.first.memory + JUMP,
            None => over(|u| u.memory),
        };
        memory || over(|u| u.handles) || over(|u| u.threads)
    }
}

/// 相邻两段的内存中位数之差除以两段中点之间实际换的次数，再取中位数。
fn steady(samples: &[Usage], swaps: &[u64]) -> f64 {
    let size = (samples.len() / PARTS).max(1);
    let parts: Vec<_> = samples
        .chunks_exact(size)
        .zip(swaps.chunks_exact(size))
        .map(|(s, n)| (middle(s).memory, n[size / 2]))
        .collect();
    let mut rates: Vec<_> = parts
        .windows(2)
        .map(|w| {
            let [(a, start), (b, end)] = [w[0], w[1]];
            b.saturating_sub(a) as f64 / (end - start) as f64
        })
        .collect();
    rates.sort_unstable_by(f64::total_cmp);
    rates[rates.len() / 2]
}

/// 每一项各自的中位数。
fn middle(samples: &[Usage]) -> Usage {
    let of = |f: fn(&Usage) -> u64| {
        let mut all: Vec<_> = samples.iter().map(f).collect();
        all.sort_unstable();
        all[all.len() / 2]
    };
    Usage {
        memory: of(|u| u.memory),
        handles: of(|u| u.handles),
        threads: of(|u| u.threads),
    }
}

/// 编译线镜像。`x` 和宿主放在同一个目录，要先 `cargo build`。
fn build(port: u16) -> Lab {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("soak");
    let _ = std::fs::remove_dir_all(&root);
    let lab = Lab {
        images: root.join("images"),
        files: root.join("files"),
        port,
    };
    let source = root.join("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&lab.files).unwrap();
    std::fs::write(source.join("soak.x"), include_str!("soak/soak.x")).unwrap();
    let pack = format!("pack soak @1.0.0\n\nallow net \"127.0.0.1:{port}\"\n");
    std::fs::write(source.join("x.pack"), pack).unwrap();
    let x = Path::new(env!("CARGO_BIN_EXE_xhost")).with_file_name(if cfg!(windows) {
        "x.exe"
    } else {
        "x"
    });
    let out = Command::new(&x)
        .arg("build")
        .arg(&source)
        .args(["--offline", "--out"])
        .arg(&lab.images)
        .output()
        .unwrap_or_else(|e| panic!("先运行 cargo build --workspace（{}：{e}）", x.display()));
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    lab
}

#[test]
#[ignore = "长跑测试，要时手动跑"]
fn long_run() {
    let only = std::env::var("SOAK_ONLY").unwrap_or_default();
    let run = std::env::var("SOAK_SECONDS").map_or(10, |s| s.parse().unwrap());
    let names: Vec<_> = NAMES
        .into_iter()
        .filter(|n| only.split(',').any(|o| n.contains(o)))
        .collect();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let lab = build(listener.local_addr().unwrap().port());
    std::thread::spawn(|| serve(listener));

    let next = AtomicUsize::new(0);
    let bad = Mutex::new(Vec::new());
    println!("名字：做了几遍；前一半 → 后一半的内存（KB）、句柄、线程");
    std::thread::scope(|s| {
        for _ in 0..JOBS.min(names.len()) {
            s.spawn(|| {
                while let Some(name) = names.get(next.fetch_add(1, SeqCst)) {
                    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        lab.run(name, Duration::from_secs(run))
                    }));
                    let Ok(r) = done else {
                        bad.lock().unwrap().push(format!("{name}：做不下去"));
                        continue;
                    };
                    let (a, b) = (r.first, r.second);
                    let line = format!(
                        "{name}：{} 遍；内存 {} → {}，句柄 {} → {}，线程 {} → {}",
                        r.count,
                        a.memory >> 10,
                        b.memory >> 10,
                        a.handles,
                        b.handles,
                        a.threads,
                        b.threads
                    );
                    let line = match r.steady {
                        Some(rate) => format!("{line}；每次换版本稳定增长 {rate:.2} 字节"),
                        None => line,
                    };
                    println!("{} {line}", if r.grows() { "涨" } else { "好" });
                    if r.grows() {
                        bad.lock().unwrap().push(line);
                    }
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// “织入再拆出”用的子进程：读一行数字，织入、拆出这么多遍，写一行“做完”。单独运行时什么也不做。
#[test]
#[ignore = "长跑测试自己启动的子进程"]
fn come_and_go() {
    let Some(image) = std::env::var_os("SOAK_IMAGE") else {
        return;
    };
    let rt = x_runtime::Runtime::new().unwrap();
    for line in std::io::stdin().lines() {
        for _ in 0..line.unwrap().parse().unwrap() {
            let id = rt.weave(Path::new(&image)).unwrap();
            rt.settle();
            rt.unweave(id);
            drop(rt.take_events());
        }
        println!("做完");
    }
}
