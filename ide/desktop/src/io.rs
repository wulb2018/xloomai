//! OS primitives for the trusted X strand. No browser message can request these.
//! Only opaque bytes cross this boundary. The X program owns protocol state.

use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
mod guard;
mod practice;
pub(crate) use practice::sweep;
use x_keys::{Keys, Secret};
use x_transfer::Url;

type Result<T> = std::result::Result<T, String>;
const MAX: u64 = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(45);
const SETTLE: Duration = Duration::from_secs(5);
type Dict = BTreeMap<String, String>;

#[derive(Deserialize, Default)]
#[serde(default)]
struct Target {
    url: String,
    command: String,
    args: Vec<String>,
    empty_folders: Vec<String>,
    /// Trial runs work on a copy of what this application has saved.
    copy_data: String,
    file_guard: Option<guard::Evidence>,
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

// The receiver owns a single HTTP response. X requests the next group of
// lines explicitly. Dropping the receiver also stops a blocked producer.
struct PendingHttp {
    _cancel: tokio::sync::oneshot::Sender<()>,
    reply: tokio::sync::mpsc::Receiver<x_transfer::Delivery>,
}

impl PendingHttp {
    fn begin(op: Operation, deadline: Instant) -> Result<Self> {
        use x_transfer::header::{HeaderMap, HeaderName, HeaderValue};
        use x_transfer::{Access, Payload, Request};
        let url = Url::parse(&op.target.url).map_err(|_| x_ide_text::t!("地址无效"))?;
        let get = op.channel == "get";
        let mut headers = HeaderMap::new();
        for (name, value) in op.target.headers.into_iter().chain(op.headers) {
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| x_ide_text::t!("请求头无效"))?;
            if value.contains("${key}") {
                return Err(x_ide_text::t!("未绑定凭据。").into());
            }
            let mut value = HeaderValue::from_str(&value).map_err(|_| x_ide_text::t!("请求头无效"))?;
            if !op.credential.is_empty() {
                value.set_sensitive(true);
            }
            headers
                .try_append(name, value)
                .map_err(|_| x_ide_text::t!("请求头过多。"))?;
        }
        let request = Request {
            url,
            headers,
            read: op.read,
            max_bytes: MAX as usize,
            connect_timeout: TIMEOUT,
            access: if get {
                Access::PublicPage
            } else {
                Access::Approved
            },
            payload: if get {
                Payload::Get
            } else {
                Payload::Text(op.write)
            },
        };
        let (cancel, stopped) = tokio::sync::oneshot::channel();
        let (tx, reply) = tokio::sync::mpsc::channel(1);
        thread::Builder::new()
            .spawn(move || {
                let stream = (!get && request.read).then_some(&tx);
                let result = x_transfer::run(request, deadline, stopped, stream);
                let _ = tx.blocking_send(result);
            })
            .map_err(|_| x_ide_text::t!("无法启动网络读写。"))?;
        Ok(Self {
            _cancel: cancel,
            reply,
        })
    }

    fn poll(&mut self) -> Option<Value> {
        use x_transfer::Error;
        let result = match self.reply.try_recv() {
            Ok(value) => value,
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) => return None,
            Err(_) => return Some(json!({"error":x_ide_text::t!("数据通道已关闭")})),
        };
        Some(match result {
            Ok(packet) => {
                json!({"body":packet.body,"headers":packet.headers,"streaming":packet.streaming,"total":packet.total})
            }
            Err(e) => {
                let why = match e {
                    Error::Status(code) => return Some(json!({"error":format!("HTTP {code}")})),
                    Error::Address => x_ide_text::t!("仅允许 HTTPS 或本机 HTTP。"),
                    Error::PublicOnly => x_ide_text::t!("只允许公开的网页地址"),
                    Error::Resolution => x_ide_text::t!("找不到网页地址"),
                    Error::Build => x_ide_text::t!("无法建立网络连接"),
                    Error::Connection => x_ide_text::t!("网络读写失败"),
                    Error::Read | Error::Utf8 => x_ide_text::t!("读取回复失败"),
                    Error::Limit => x_ide_text::t!("回复超过 2 MiB"),
                    Error::Deadline => x_ide_text::t!("读写超时"),
                    Error::Cancelled => x_ide_text::t!("网络读写已停止。"),
                    Error::Incomplete => x_ide_text::t!("事件流在请求完成前结束。"),
                };
                json!({"error":why})
            }
        })
    }
}

// A controlled host cannot launch the requested program until we write its
// first call. Group it before enabling the writer so closing the pipe also
// covers a suspended child that the host has not yet assigned to its own job.
pub(crate) fn control_job(host: &Child) -> std::io::Result<OwnedHandle> {
    use windows_sys::Win32::System::JobObjects::*;
    // SAFETY: the unnamed handle is owned here, the child handle is borrowed
    // for this call and the extended limits have the Windows layout and size.
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, host.as_raw_handle()) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(job)
    }
}

struct Pipe {
    job: Option<OwnedHandle>,
    child: Child,
    send: Option<Sender<String>>,
    receive: Receiver<String>,
    // Drop runs after the child is reaped, including timeout and cancellation.
    _empty_folders: Vec<tempfile::TempDir>,
    _practice: Option<practice::Practice>,
    file_guard: Option<guard::Pinned>,
}

impl Pipe {
    /// Close the input and let an application undo its effects and save.
    fn settle(&mut self) {
        self.send = None;
        let end = Instant::now() + SETTLE;
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < end {
            // A full output queue must not keep the child from ending.
            while self.receive.try_recv().is_ok() {}
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        drop(self.job.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Pipe {
    fn open(t: Target, controlled: bool) -> Result<Self> {
        let name = t.command.to_ascii_lowercase();
        if name.is_empty()
            || name.ends_with(".bat")
            || name.ends_with(".cmd")
            || t.env.values().any(|v| v.contains("${key}"))
        {
            return Err(x_ide_text::t!("请指定可直接启动的程序，并检查环境变量。").into());
        }
        let file_guard = t.file_guard.map(guard::Evidence::pin).transpose()?;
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
                return Err(x_ide_text::t!("试启动文件夹依赖名无效。").into());
            }
            let folder = tempfile::Builder::new()
                .prefix("x-trial-")
                .tempdir()
                .map_err(|e| x_ide_text::t!("无法创建试启动目录。{1}", e))?;
            let path = folder.path().to_str().ok_or(x_ide_text::t!("试启动目录路径无效。"))?;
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
            .map_err(|e| x_ide_text::t!("启动程序失败。{1}", e))?;
        let job = if controlled {
            match control_job(&child) {
                Ok(job) => Some(job),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(x_ide_text::t!("无法监管工具进程，未开始调用。{1}", e));
                }
            }
        } else {
            None
        };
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
            job,
            send: Some(send),
            receive,
            _empty_folders: empty_folders,
            _practice: None,
            file_guard,
        })
    }
}

pub fn binding(slot: &str, endpoint: &str) -> Result<String> {
    if endpoint.is_empty() {
        return x_keys::check(slot, "local-process.invalid");
    }
    let url = Url::parse(endpoint).map_err(|_| x_ide_text::t!("服务地址无效"))?;
    if url.scheme() != "https" {
        return Err(x_ide_text::t!("带凭据的接口须使用 HTTPS。").into());
    }
    x_keys::check(
        slot,
        &format!(
            "{}:{}",
            url.host_str().ok_or(x_ide_text::t!("缺少主机名"))?,
            url.port().unwrap_or(443)
        ),
    )
}

#[derive(Default)]
pub struct Device {
    secret: Option<Secret>,
    pipe: Option<Pipe>,
    network: Option<PendingHttp>,
    deadline: Option<Instant>,
    finish: bool,
    immediate: Option<Value>,
}

impl Device {
    /// End a running application the way it ends by itself, with a time limit.
    pub fn settle(&mut self) {
        if let Some(pipe) = &mut self.pipe {
            pipe.settle();
        }
        self.pipe = None;
    }

    /// One more line for the program that is already running.
    pub fn write(&mut self, line: String, until: Instant) -> Result<()> {
        self.pipe
            .as_ref()
            .and_then(|pipe| pipe.send.as_ref()?.send(line).ok())
            .ok_or(x_ide_text::t!("程序已经停了。"))?;
        self.finish = false;
        self.immediate = None;
        self.deadline = Some(until);
        Ok(())
    }

    /// Read on after a line that was no answer, within the same limit.
    pub fn resume(&mut self, until: Instant) {
        self.deadline = Some(until);
    }

    /// A line nobody asked for, or an error once the program has ended.
    pub fn idle(&mut self) -> Option<std::result::Result<String, ()>> {
        let Some(pipe) = &self.pipe else {
            return Some(Err(()));
        };
        match pipe.receive.try_recv() {
            Ok(line) => Some(Ok(line)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(())),
        }
    }

    pub fn begin(&mut self, raw: &str, group: &str, bin: &Path, root: &Path) {
        if let Err(e) = self.launch(raw, group, bin, root) {
            self.immediate = Some(json!({"error":e}));
            self.finish = true;
        }
    }
    fn launch(&mut self, raw: &str, group: &str, bin: &Path, root: &Path) -> Result<()> {
        let mut op: Operation = serde_json::from_str(raw).map_err(|_| x_ide_text::t!("读写参数无效"))?;
        if op.channel == "http_next" || op.channel == "http_end" {
            if self.network.is_none()
                || op.start
                || !op.credential.is_empty()
                || !op.write.is_empty()
                || !op.target.url.is_empty()
                || !op.target.command.is_empty()
                || op.target.file_guard.is_some()
                || !op.headers.is_empty()
            {
                return Err(x_ide_text::t!("没有可继续的网络读取。").into());
            }
            if op.channel == "http_end" {
                self.network = None;
                self.secret = None;
                self.immediate = Some(json!({"body":""}));
            }
            // Keep the original deadline. No request or permission is renewed.
            return Ok(());
        }
        self.network = None;
        if let Some(receipt) = guard::inspect(&op, bin)? {
            self.finish = true;
            self.immediate = Some(receipt);
            return Ok(());
        }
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
                return Err(x_ide_text::t!("试启动参数无效。").into());
            }
            op.target.command = bin
                .join("xhost.exe")
                .into_os_string()
                .into_string()
                .map_err(|_| x_ide_text::t!("试启动宿主路径无效。"))?;
            // The trusted strand supplies an opaque version key, never a state path.
            let key = &op.target.profile;
            if !key.is_empty() {
                if key.len() != 64 || !key.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
                    return Err(x_ide_text::t!("独立版本标识无效。").into());
                }
                let state = root
                    .join("parallel")
                    .join(key)
                    .into_os_string()
                    .into_string()
                    .map_err(|_| x_ide_text::t!("独立数据路径无效。"))?;
                op.target.args.splice(1..1, ["--state".into(), state]);
            }
        } else if !op.target.empty_folders.is_empty() || !op.target.profile.is_empty() {
            return Err(x_ide_text::t!("临时文件夹只能用于独立试启动。").into());
        }
        let copied = std::mem::take(&mut op.target.copy_data);
        if !copied.is_empty()
            && (op.channel != "player"
                || !op.start
                || op.target.args.first().map(String::as_str) != Some("--control")
                || op.target.args.iter().any(|arg| arg == "--state"))
        {
            return Err(x_ide_text::t!("数据副本只能用于试运行。").into());
        }
        if !op.credential.is_empty() {
            let address = binding(&op.credential, &op.target.url)?;
            let (secret, bound) = Keys::open(&format!("ext-{group}"))?
                .get(&op.credential)?
                .ok_or(x_ide_text::t!("请先用 /凭据 名称 保存连接器密钥。"))?;
            if address != bound {
                return Err(x_ide_text::t!("凭据绑定的地址已变化。").into());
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
        let deadline = Instant::now() + TIMEOUT;
        self.deadline = Some(deadline);
        if !op.target.url.is_empty() {
            self.network = Some(PendingHttp::begin(op, deadline)?);
        } else {
            if op.start {
                // The next version may open the same saved data.
                if op.channel == "player" || op.channel == "stage" {
                    self.settle();
                }
                self.pipe = None;
                // The previous host has saved by now, so the copy is complete.
                let practice = if copied.is_empty() {
                    None
                } else {
                    let made = practice::Practice::make(root, &crate::place::here().desk, &copied)?;
                    let state = made
                        .state()
                        .into_os_string()
                        .into_string()
                        .map_err(|_| x_ide_text::t!("数据副本的路径无效。"))?;
                    op.target.args.splice(1..1, ["--state".into(), state]);
                    self.deadline = Some(Instant::now() + TIMEOUT);
                    Some(made)
                };
                let controlled = op.channel == "local_tool";
                if controlled {
                    if op.target.args.first().map(String::as_str) != Some("--control") {
                        return Err(x_ide_text::t!("缺少受管工具控制通道。").into());
                    }
                    op.target.command = bin
                        .join("xhost.exe")
                        .into_os_string()
                        .into_string()
                        .map_err(|_| x_ide_text::t!("工具宿主路径无效。"))?;
                }
                let mut pipe = Pipe::open(op.target, controlled)?;
                pipe._practice = practice;
                self.pipe = Some(pipe);
            }
            let pipe = self.pipe.as_ref().ok_or(x_ide_text::t!("进程未启动"))?;
            if !op.write.is_empty() {
                if let Some(guard) = &pipe.file_guard {
                    guard.verify()?;
                }
                pipe.send
                    .as_ref()
                    .and_then(|send| send.send(op.write).ok())
                    .ok_or(x_ide_text::t!("无法写入进程"))?;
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
            Ok(json!({"error":x_ide_text::t!("读写超时")}))
        } else if let Some(net) = &mut self.network {
            Ok(net.poll()?)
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
            Err(_) => json!({"error":x_ide_text::t!("数据通道已关闭")}),
        };
        if let Some(secret) = &self.secret {
            if value["headers"].as_object().is_some_and(|items| {
                items
                    .values()
                    .any(|v| v.as_str().is_some_and(|raw| raw.contains(secret.expose())))
            }) || value.to_string().contains(secret.expose())
                || value["body"]
                    .as_str()
                    .is_some_and(|s| s.contains(secret.expose()))
            {
                self.network = None;
                self.deadline = None;
                self.pipe = None;
                self.secret = None;
                return Some(json!({"error":x_ide_text::t!("响应包含凭据，已丢弃。")}));
            }
        }
        if value["streaming"] != true {
            self.deadline = None;
            self.network = None;
            self.secret = None;
            if self.finish || value["error"].is_string() {
                self.pipe = None;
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
        let job = self.handles.remove(&id).ok_or(x_ide_text::t!("没有这个后台命令"))?;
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

    pub fn begin(&mut self, request: Value) {
        if let Err(why) = self.apply(request) {
            self.result = Some(json!({"error":why}));
        }
    }
    fn apply(&mut self, mut request: Value) -> Result<()> {
        let start = request["start"].as_bool().ok_or(x_ide_text::t!("缺少启动指令"))?;
        let finish = request["finish"].as_bool().ok_or(x_ide_text::t!("缺少释放指令"))?;
        let spec = request["target"].take();
        if finish {
            let id = spec["id"].as_u64().ok_or(x_ide_text::t!("缺少进程编号"))?;
            if start
                || request["read"] != false
                || self
                    .handles
                    .get(&id)
                    .and_then(|job| job.wait(Duration::ZERO))
                    .is_none()
            {
                return Err(x_ide_text::t!("只能释放已结束的进程").into());
            }
            self.release(id)?;
            self.result = Some(json!({"id":id,"released":true}));
            return Ok(());
        }
        let op: ProcessOp = serde_json::from_value(spec).map_err(|_| x_ide_text::t!("进程参数无效"))?;
        if start == op.command.is_empty() || op.seconds > 600 || (start && op.stop) {
            return Err(x_ide_text::t!("进程指令不一致").into());
        }
        if start {
            if self.handles.contains_key(&op.id) || self.handles.len() >= 10 {
                return Err(x_ide_text::t!("没有空闲的进程槽。").into());
            }
            if let Some(reason) = x_shell::refuse(&op.command) {
                return Err(reason);
            }
            let job = x_shell::Job::start(&op.command, Path::new(&op.folder))?;
            self.handles.insert(op.id, job);
        }
        if !self.handles.contains_key(&op.id) {
            return Err(x_ide_text::t!("没有这个进程。").into());
        }
        if op.stop {
            self.release(op.id)?;
            self.result = Some(json!({"id":op.id,"stopped":true}));
        } else {
            self.current = Some((op.id, Instant::now() + Duration::from_secs(op.seconds)));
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
        // Keep ownership until the X caller accepts the terminal reply.
        self.current = None;
        Some(json!({"id":id,"running":code.is_none(),"code":code,"output":output}))
    }
}
