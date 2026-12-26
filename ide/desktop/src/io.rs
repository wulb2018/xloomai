//! OS primitives for the trusted X strand. No browser message can request these.
//! Only opaque bytes cross this boundary. The X program owns protocol state.
use base64::prelude::{Engine, BASE64_STANDARD};
use reqwest::{blocking::Client, redirect::Policy, Url};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    net::{IpAddr, ToSocketAddrs},
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use x_keys::{Keys, Secret};

type Result<T> = std::result::Result<T, String>;
const MAX: u64 = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(45);
type Dict = BTreeMap<String, String>;

#[derive(Deserialize, Default)]
#[serde(default)]
struct Target {
    path: String,
    first: u32,
    last: u32,
    picture: bool,
    url: String,
    command: String,
    args: Vec<String>,
    empty_folders: Vec<String>,
    profile: String,
    env: Dict,
    headers: Dict,
}

#[derive(Deserialize)]
struct Operation {
    credential: String,
    channel: String,
    target: Target,
    start: bool,
    finish: bool,
    write: String,
    read: bool,
    headers: Dict,
}

fn request_bytes(op: Operation) -> Result<Value> {
    if op.channel == "pdf" {
        let path = std::path::Path::new(&op.target.path);
        if !path.is_absolute()
            || !op.target.path.to_ascii_lowercase().ends_with(".pdf")
            || op.target.first == 0
            || op.target.first > op.target.last
        {
            return Err("无效的 PDF 或页码".into());
        }
        let first = op.target.first;
        if op.target.picture {
            let count = x_pdf::pages(path)?;
            if first > count || op.target.last - first >= 5 {
                return Err("页码越界".into());
            }
            let mut images = Vec::new();
            let mut bytes = 0;
            for page in first..=op.target.last.min(count) {
                let data = x_pdf::draw(path, page, 1000)?;
                bytes += data.len();
                if bytes > 600000 {
                    return Err("图片过大，请缩小页码范围。".into());
                }
                images.push(BASE64_STANDARD.encode(data));
            }
            return Ok(json!({"images":images,"count":count}));
        }
        let pages = x_pdf::text(path)?;
        if first as usize > pages.len() {
            return Err("页码越界".into());
        }
        let mut selected = Vec::new();
        let mut available = 30000;
        for page in &pages[(first - 1) as usize..pages.len().min(op.target.last as usize)] {
            if available == 0 {
                break;
            }
            let value: String = page.chars().take(available).collect();
            available -= value.chars().count();
            selected.push(value);
        }
        return Ok(json!({"pages":selected,"count":pages.len()}));
    }
    let url = Url::parse(&op.target.url).map_err(|_| "地址无效")?;
    let get = op.channel == "get";
    if !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https"
            || url.scheme() == "http"
                && (get || matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))))
    {
        return Err("仅允许 HTTPS 或本机 HTTP。".into());
    }
    let mut builder = Client::builder();
    if get {
        let host = url.host_str().ok_or("缺少主机名")?;
        let port = url.port_or_known_default().ok_or("端口无效")?;
        if !host.contains('.') || !matches!(port, 80 | 443) {
            return Err("只允许公开的网页地址".into());
        }
        let address=(host,port).to_socket_addrs().map_err(|_|"找不到网页地址")?
            .find(|a| matches!(a.ip(),IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_private() && !ip.is_link_local() && !ip.is_documentation() && ip.octets()[0]>0 && ip.octets()[0]<224 && !(ip.octets()[0]==100 && (64..128).contains(&ip.octets()[1]))))
            .ok_or("没有公开的 IPv4 地址")?;
        builder = builder.no_proxy().resolve(host, address);
    }
    let client = builder
        .timeout(TIMEOUT)
        .redirect(Policy::none())
        .build()
        .map_err(|_| "无法建立网络连接")?;
    let mut request = if get {
        client.get(url)
    } else {
        client.post(url)
    };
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
    // Drop runs after the child is reaped, including timeout and cancellation.
    _empty_folders: Vec<tempfile::TempDir>,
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
        let mut empty_folders = Vec::new();
        for key in &t.empty_folders {
            if key.is_empty() || key.contains(['=', '\0']) {
                return Err("试启动文件夹依赖名无效。".into());
            }
            let folder = tempfile::Builder::new()
                .prefix("x-trial-")
                .tempdir()
                .map_err(|e| format!("无法创建试启动目录。{e}"))?;
            let path = folder.path().to_str().ok_or("试启动目录路径无效。")?;
            cmd.arg("--allow-read").arg(format!("{key}={path}"));
            empty_folders.push(folder);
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
            _empty_folders: empty_folders,
        })
    }
}

pub fn binding(slot: &str, endpoint: &str) -> Result<String> {
    if endpoint.is_empty() {
        return x_keys::check(slot, "local-process.invalid");
    }
    let url = Url::parse(endpoint).map_err(|_| "服务地址无效")?;
    if url.scheme() != "https" {
        return Err("带凭据的接口须使用 HTTPS。".into());
    }
    x_keys::check(
        slot,
        &format!(
            "{}:{}",
            url.host_str().ok_or("缺少主机名")?,
            url.port().unwrap_or(443)
        ),
    )
}

#[derive(Default)]
pub struct Device {
    secret: Option<Secret>,
    pipe: Option<Pipe>,
    network: Option<Receiver<Value>>,
    deadline: Option<Instant>,
    finish: bool,
    immediate: Option<Value>,
}

impl Device {
    pub fn begin(&mut self, raw: &str, group: &str, bin: &Path, root: &Path) {
        if let Err(e) = self.launch(raw, group, bin, root) {
            self.immediate = Some(json!({"error":e}));
            self.finish = true;
        }
    }
    fn launch(&mut self, raw: &str, group: &str, bin: &Path, root: &Path) -> Result<()> {
        let mut op: Operation = serde_json::from_str(raw).map_err(|_| "读写参数无效")?;
        if op.channel == "trial" && op.start {
            // A trial may only boot the packaged host with candidate images.
            if !op.credential.is_empty()
                || !op.target.env.is_empty()
                || !op.target.url.is_empty()
                || !op.write.is_empty()
                || op.target.args.first().map(String::as_str) != Some("--control")
                || op.target.args.len() < 2
                || op.target.args[1..]
                    .iter()
                    .any(|arg| !Path::new(arg).is_absolute() || !arg.ends_with(".xs"))
            {
                return Err("试启动参数无效。".into());
            }
            op.target.command = bin
                .join("xhost.exe")
                .into_os_string()
                .into_string()
                .map_err(|_| "试启动宿主路径无效。")?;
            // The trusted strand supplies an opaque version key, never a state path.
            let key = &op.target.profile;
            if !key.is_empty() {
                if key.len() != 64 || !key.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
                    return Err("独立版本标识无效。".into());
                }
                let state = root
                    .join("parallel")
                    .join(key)
                    .into_os_string()
                    .into_string()
                    .map_err(|_| "独立数据路径无效。")?;
                op.target.args.splice(1..1, ["--state".into(), state]);
            }
        } else if !op.target.empty_folders.is_empty() || !op.target.profile.is_empty() {
            return Err("临时文件夹只能用于独立试启动。".into());
        }
        if !op.credential.is_empty() {
            let address = binding(&op.credential, &op.target.url)?;
            let (secret, bound) = Keys::open(&format!("ext-{group}"))?
                .get(&op.credential)?
                .ok_or("请先用 /凭据 名称 保存连接器密钥。")?;
            if address != bound {
                return Err("凭据绑定的地址已变化。".into());
            }
            for value in op
                .target
                .headers
                .values_mut()
                .chain(op.target.env.values_mut())
            {
                *value = value.replace("${key}", secret.expose());
            }
            self.secret = Some(secret);
        } else {
            self.secret = None;
        }
        self.finish = op.finish;
        self.deadline = Some(Instant::now() + TIMEOUT);
        if op.channel == "pdf" || !op.target.url.is_empty() {
            let (tx, rx) = mpsc::channel();
            self.network = Some(rx);
            thread::spawn(move || {
                let _ = tx.send(request_bytes(op).unwrap_or_else(|e| json!({"error":e})));
            });
        } else {
            if op.start {
                self.pipe = None;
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
        if let Some(secret) = &self.secret {
            if value.to_string().contains(secret.expose())
                || value["body"]
                    .as_str()
                    .is_some_and(|s| s.contains(secret.expose()))
            {
                return Some(json!({"error":"响应包含凭据，已丢弃。"}));
            }
        }
        Some(value)
    }
}

// Process handles belong to this instance of the trusted X control strand.
// No policy or scheduling state is stored in a WebView.
#[derive(Default)]
pub struct Processes {
    handles: BTreeMap<u64, x_shell::Job>,
    current: Option<(u64, Instant)>,
    result: Option<Value>,
}

#[derive(Deserialize)]
struct ProcessOp {
    id: u64,
    command: String,
    folder: String,
    seconds: u64,
    stop: bool,
}

impl Processes {
    pub fn release(&mut self, id: u64) -> Result<()> {
        let job = self.handles.remove(&id).ok_or("没有这个后台命令")?;
        drop(job);
        Ok(())
    }

    // A readiness snapshot never drains stdout or frees a handle. X decides whom to notify.
    pub fn finished(&self) -> Vec<Value> {
        self.handles
            .iter()
            .filter_map(|(&id, job)| {
                job.wait(Duration::ZERO)
                    .map(|code| json!({"id":id,"code":code}))
            })
            .collect()
    }

    pub fn begin(&mut self, spec: Value) {
        if let Err(why) = self.start(spec) {
            self.result = Some(json!({"error":why}));
        }
    }
    fn start(&mut self, spec: Value) -> Result<()> {
        let op: ProcessOp = serde_json::from_value(spec).map_err(|_| "进程参数无效")?;
        if !op.command.is_empty() {
            if self.handles.contains_key(&op.id) || self.handles.len() >= 10 {
                return Err("没有空闲的进程槽。".into());
            }
            if let Some(reason) = x_shell::refuse(&op.command) {
                return Err(reason);
            }
            let job = x_shell::Job::start(&op.command, std::path::Path::new(&op.folder))?;
            self.handles.insert(op.id, job);
        }
        if !self.handles.contains_key(&op.id) {
            return Err("没有这个进程。".into());
        }
        if op.stop {
            self.handles.remove(&op.id);
            self.result = Some(json!({"id":op.id,"stopped":true}));
        } else {
            self.current = Some((
                op.id,
                Instant::now() + Duration::from_secs(op.seconds.min(600)),
            ));
        }
        Ok(())
    }
    pub fn poll(&mut self) -> Option<Value> {
        if let Some(value) = self.result.take() {
            return Some(value);
        }
        let (id, until) = self.current?;
        let job = self.handles.get(&id)?;
        let code = job.wait(Duration::ZERO);
        if code.is_none() && Instant::now() < until {
            return None;
        }
        let output = job.read();
        if code.is_some() {
            self.handles.remove(&id);
        }
        self.current = None;
        Some(json!({"id":id,"running":code.is_none(),"code":code,"output":output}))
    }
}
