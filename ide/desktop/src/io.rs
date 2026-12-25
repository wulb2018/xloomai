//! OS primitives for the trusted X strand. No browser message can request these.
//! Only opaque bytes cross this boundary. The X program owns protocol state.
use reqwest::{blocking::Client, redirect::Policy, Url};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;
const MAX: u64 = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(45);
type Dict = BTreeMap<String, String>;

#[derive(Deserialize, Default)]
#[serde(default)]
struct Target {
    url: String,
    command: String,
    args: Vec<String>,
    env: Dict,
    headers: Dict,
}

#[derive(Deserialize)]
struct Operation {
    target: Target,
    start: bool,
    finish: bool,
    write: String,
    read: bool,
    headers: Dict,
}

fn post(op: Operation) -> Result<Value> {
    let url = Url::parse(&op.target.url).map_err(|_| "地址无效")?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https"
            || url.scheme() == "http"
                && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")))
    {
        return Err("仅允许 HTTPS 或本机 HTTP。".into());
    }
    let client = Client::builder()
        .timeout(TIMEOUT)
        .redirect(Policy::none())
        .build()
        .map_err(|_| "无法建立网络连接")?;
    let mut request = client.post(url);
    for (name, value) in op.target.headers.into_iter().chain(op.headers) {
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "host" | "content-length" | "transfer-encoding" | "connection"
        ) {
            return Err("请求头无效".into());
        }
        if value.contains("${key}") {
            return Err("未绑定凭据。".into());
        }
        request = request.header(name, value);
    }
    let response = request.body(op.write).send().map_err(|_| "网络读写失败")?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let headers: Dict = response
        .headers()
        .iter()
        .filter_map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned())))
        .collect();
    let mut body = String::new();
    if op.read {
        response
            .take(MAX + 1)
            .read_to_string(&mut body)
            .map_err(|_| "读取回复失败")?;
        if body.len() as u64 > MAX {
            return Err("回复超过 2 MiB".into());
        }
    }
    Ok(json!({"body":body,"headers":headers}))
}

struct Pipe {
    child: Child,
    send: Sender<String>,
    receive: Receiver<String>,
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Pipe {
    fn open(t: Target) -> Result<Self> {
        let name = t.command.to_ascii_lowercase();
        if name.is_empty()
            || name.ends_with(".bat")
            || name.ends_with(".cmd")
            || t.env.values().any(|v| v.contains("${key}"))
        {
            return Err("请指定可直接启动的程序，并检查环境变量。".into());
        }
        let mut cmd = Command::new(&t.command);
        cmd.env_clear();
        for key in [
            "SystemRoot",
            "PATH",
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
            "TEMP",
            "TMP",
            "PATHEXT",
            "PROGRAMFILES",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        let mut child = cmd
            .args(t.args)
            .envs(t.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(0x08000000)
            .spawn()
            .map_err(|e| format!("启动程序失败。{e}"))?;
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let (send, rx) = mpsc::channel::<String>();
        let (tx, receive) = mpsc::sync_channel(8);
        thread::spawn(move || {
            for s in rx {
                if writeln!(input, "{s}").and_then(|_| input.flush()).is_err() {
                    break;
                }
            }
        });
        thread::spawn(move || loop {
            let mut line = String::new();
            match Read::by_ref(&mut output).take(MAX + 1).read_line(&mut line) {
                Ok(n) if n > 0 && (n as u64) <= MAX => {}
                _ => break,
            }
            if tx.send(line).is_err() {
                break;
            }
        });
        Ok(Self {
            child,
            send,
            receive,
        })
    }
}

#[derive(Default)]
pub struct Device {
    pipe: Option<Pipe>,
    network: Option<Receiver<Value>>,
    deadline: Option<Instant>,
    finish: bool,
    immediate: Option<Value>,
}

impl Device {
    pub fn begin(&mut self, raw: &str) {
        if let Err(e) = self.launch(raw) {
            self.immediate = Some(json!({"error":e}));
            self.finish = true;
        }
    }
    fn launch(&mut self, raw: &str) -> Result<()> {
        let op: Operation = serde_json::from_str(raw).map_err(|_| "读写参数无效")?;
        self.finish = op.finish;
        self.deadline = Some(Instant::now() + TIMEOUT);
        if !op.target.url.is_empty() {
            let (tx, rx) = mpsc::channel();
            self.network = Some(rx);
            thread::spawn(move || {
                let _ = tx.send(post(op).unwrap_or_else(|e| json!({"error":e})));
            });
        } else {
            if op.start {
                self.pipe = Some(Pipe::open(op.target)?);
            }
            let pipe = self.pipe.as_ref().ok_or("进程未启动")?;
            if !op.write.is_empty() {
                pipe.send.send(op.write).map_err(|_| "无法写入进程")?;
            }
            if !op.read {
                self.immediate = Some(json!({"body":""}));
            }
        }
        Ok(())
    }
    pub fn poll(&mut self) -> Option<Value> {
        let result = if let Some(v) = self.immediate.take() {
            Ok(v)
        } else if self.deadline? <= Instant::now() {
            Ok(json!({"error":"读写超时"}))
        } else if let Some(net) = &self.network {
            net.try_recv()
        } else {
            self.pipe
                .as_ref()?
                .receive
                .try_recv()
                .map(|body| json!({"body":body}))
        };
        let value = match result {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => json!({"error":"数据通道已关闭"}),
        };
        self.deadline = None;
        self.network = None;
        if self.finish || value["error"].is_string() {
            self.pipe = None;
        }
        Some(value)
    }
}
