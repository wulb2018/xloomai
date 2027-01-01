//! 运行用户放行的一个程序（spec/fs.md 第 5 节）。都是阻塞的，和线的交界在 `runtime/v5/allowed`。
mod detail;
mod input;
pub(crate) mod session;
pub(crate) mod speech;
use crate::child::{StartError, Stop};
pub(crate) use detail::*;
use input::Writer;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// 标准输出、标准错误各最多留多少。
const MAX_OUTPUT: usize = 16 << 20;
/// 最多运行多久。
const LONGEST: Duration = Duration::from_secs(3600);

/// 用户放行的一个程序。
pub(crate) struct Program {
    path: PathBuf,
    environment: Option<Vec<(std::ffi::OsString, std::ffi::OsString)>>,
}

pub(crate) struct Call {
    pub args: Vec<String>,
    /// 没有时用一个空的临时文件夹。
    pub folder: Option<PathBuf>,
    pub input: Vec<u8>,
    pub limit: Duration,
}

pub(crate) struct Output {
    pub code: i32,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
    pub is_cut: bool,
}

/// 顺序和 `std.process.ProcessErr` 的分支相同。
pub(crate) enum Failure {
    Denied(String),
    Timeout,
    Failed(String),
}

impl Program {
    pub fn open(path: &Path) -> Result<Self, String> {
        let shown = path.display();
        if !path.is_absolute() {
            return Err(format!("{shown} is not the full path of a program"));
        }
        // 不换成链接指向的位置：有的程序看自己是从哪里启动的，例如 Python 的虚拟环境。
        let path =
            std::path::absolute(path).map_err(|e| format!("cannot open program {shown}: {e}"))?;
        let info = path.metadata();
        let info = info.map_err(|e| format!("cannot open program {shown}: {e}"))?;
        if !info.is_file() {
            return Err(format!("{shown} is not a program"));
        }
        if path.to_str().is_none() {
            return Err(format!(
                "the name of {shown} has characters that cannot be shown"
            ));
        }
        #[cfg(windows)]
        {
            let kind = path.extension().unwrap_or_default().to_ascii_lowercase();
            if kind == "bat" || kind == "cmd" {
                return Err(format!(
                    "{shown} is a batch file, which would run its arguments as commands; grant the program that it runs instead"
                ));
            }
            if kind != "exe" && kind != "com" {
                return Err(format!(
                    "{shown} is not a program; the name must end in .exe"
                ));
            }
        }
        #[cfg(unix)]
        if std::os::unix::fs::PermissionsExt::mode(&info.permissions()) & 0o111 == 0 {
            return Err(format!("{shown} has no permission to run"));
        }
        Ok(Self {
            path,
            environment: None,
        })
    }
    pub fn with_environment(
        mut self,
        values: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    ) -> Result<Self, String> {
        if values
            .iter()
            .any(|(k, v)| secret_name(k) || v.as_encoded_bytes().contains(&0))
        {
            return Err("the program environment has a reserved name or an invalid value".into());
        }
        self.environment = Some(values);
        Ok(self)
    }

    pub fn place(&self) -> String {
        self.path.to_string_lossy().into()
    }

    /// 同一次执行保留兼容回答与结构化事实。
    pub fn run(&self, call: Call, stop: &Stop) -> Report {
        self.run_named(call, stop, None)
    }

    pub(super) fn run_named(&self, call: Call, stop: &Stop, _original: Option<&Path>) -> Report {
        if call.limit.is_zero() {
            return Detail::before(Stage::Limit, Cause::library(Reason::TimedOut))
                .failed(Failure::Timeout);
        }
        if call.args.iter().any(|a| a.contains('\0')) {
            return Detail::before(Stage::Arguments, Cause::library(Reason::InvalidArgument))
                .failed(Failure::Failed(
                    "arguments cannot contain the character with code 0".into(),
                ));
        }
        let mut empty = None;
        let folder = match call.folder {
            Some(folder) => folder,
            None => match Empty::new() {
                Ok(made) => empty.insert(made).0.clone(),
                Err(e) => {
                    return Detail::before(Stage::Temporary, Cause::io(&e)).failed(Failure::Failed(
                        format!("cannot create a temporary folder: {e}"),
                    ))
                }
            },
        };
        let mut command = Command::new(&self.path);
        #[cfg(unix)]
        if let Some(path) = _original {
            use std::os::unix::process::CommandExt;
            command.arg0(path);
        }
        command
            .args(&call.args)
            .current_dir(&folder)
            .stdin(if call.input.is_empty() {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(values) = &self.environment {
            command.env_clear().envs(values.iter().map(|(k, v)| (k, v)));
        } else {
            hide_secrets(&mut command);
        }
        let started = Instant::now();
        let mut child = match stop.start_detailed(&mut command) {
            Ok(Some(child)) => child,
            Ok(None) => {
                return Detail::before(Stage::Start, Cause::library(Reason::Cancelled))
                    .cancelled()
                    .failed(Failure::Failed("cancelled".into()))
            }
            Err(StartError::Spawn(e)) => return self.refused(Stage::Start, &e),
            Err(StartError::Adopt(e, status)) => {
                let mut report = self.refused(Stage::Adopt, &e);
                report.detail.started = Some(true);
                report.detail.stop = Some(StopReason::AdoptFailed);
                report.detail.waited(status);
                return report;
            }
        };
        let input = child
            .stdin
            .take()
            .map(|pipe| Writer::start(pipe, call.input));
        let out = Kept::from(child.stdout.take().unwrap());
        let err = Kept::from(child.stderr.take().unwrap());
        let limit = call.limit.min(LONGEST);
        let interrupted = |cause, reason| {
            let mut detail = Detail::before(Stage::Wait, cause);
            detail.started = Some(true);
            if stop.stop_running() {
                detail.stop = Some(reason);
            } else {
                detail.stop = Some(StopReason::Cancelled);
                detail.cancelled = true;
            }
            detail
        };
        let status = loop {
            match stop.settle(&mut child) {
                Ok(Some(status)) => break status,
                Err(e) => {
                    let cause = Cause::io(&e);
                    let mut d = interrupted(cause, StopReason::WaitFailed);
                    d.wait_error = Some(cause);
                    d.stdin = input.map(Writer::snapshot);
                    d.stdout = out.snapshot();
                    d.stderr = err.snapshot();
                    return d.failed(Failure::Failed(format!(
                        "cannot wait for {}: {e}",
                        self.place()
                    )));
                }
                Ok(None) => {}
            }
            let past = started.elapsed();
            if past >= limit {
                let mut d = interrupted(Cause::library(Reason::TimedOut), StopReason::Timeout);
                loop {
                    match stop.settle(&mut child) {
                        Ok(None) => thread::sleep(Duration::from_millis(1)),
                        Ok(Some(status)) => {
                            d.waited(Ok(status));
                            break;
                        }
                        Err(e) => {
                            d.waited(Err(e));
                            break;
                        }
                    }
                }
                d.stdin = input.map(Writer::snapshot);
                d.stdout = out.snapshot();
                d.stderr = err.snapshot();
                return d.failed(Failure::Timeout);
            }
            // 短的很快就知道，长的不用一直看。
            let pause = (past / 10).clamp(Duration::from_millis(1), Duration::from_millis(50));
            thread::sleep(pause.min(limit - past));
        };
        let ((out, a), (err, b)) = (out.finish(), err.finish());
        let mut detail = Detail::finished(status, a, b);
        detail.stdin = input.map(Writer::snapshot);
        Report {
            detail,
            result: Ok(Output {
                code: detail.exit.map_or(1, Exit::compatible),
                out,
                err,
                is_cut: a.cut || b.cut,
            }),
        }
    }

    fn refused(&self, stage: Stage, e: &io::Error) -> Report {
        /// 要管理员才能运行；杀毒软件不让运行。
        const BLOCKED: [i32; 3] = [740, 225, 1260];
        let place = self.place();
        let mut cause = Cause::io(e);
        let blocked = cfg!(windows) && e.raw_os_error().is_some_and(|c| BLOCKED.contains(&c));
        let failure = if e.kind() == ErrorKind::PermissionDenied || blocked {
            cause.reason = Reason::PermissionDenied;
            Failure::Denied(format!("the system refused to run {place}: {e}"))
        } else if !self.path.is_file() {
            // 仅保留旧错误文本原有的检查，详细原因来自启动操作本身。
            Failure::Failed(format!("this program no longer exists: {place}"))
        } else {
            Failure::Failed(format!("cannot run {place}: {e}"))
        };
        Detail::before(stage, cause).failed(failure)
    }
}

/// 别的环境变量照用户的给，代理设置也在里面。
fn secret_name(name: &std::ffi::OsStr) -> bool {
    let upper = name.to_string_lossy().to_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD"]
        .iter()
        .any(|w| upper.contains(w))
}

fn hide_secrets(command: &mut Command) {
    for (name, _) in std::env::vars_os() {
        if secret_name(&name) {
            command.env_remove(name);
        }
    }
}

/// 一边运行一边收下来的输出，满了以后的读出来丢掉，免得程序停在写上。
struct Kept {
    /// 收到的，和有没有丢掉的。
    data: Arc<Mutex<(Vec<u8>, Pipe)>>,
    end: mpsc::Receiver<()>,
}
impl Kept {
    fn from(mut pipe: impl Read + Send + 'static) -> Self {
        let data = Arc::<Mutex<(Vec<u8>, Pipe)>>::default();
        let (done, end) = mpsc::channel();
        let mine = data.clone();
        thread::spawn(move || {
            let mut block = vec![0; 1 << 16];
            mine.lock().unwrap().1.received = Some(0);
            loop {
                let n = match pipe.read(&mut block) {
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Ok(0) => {
                        let mut data = mine.lock().unwrap();
                        data.1.read = data.1.received;
                        break;
                    }
                    Err(e) => {
                        mine.lock().unwrap().1.failure = Some(Cause::io(&e));
                        break;
                    }
                    Ok(n) => n,
                };
                let mut data = mine.lock().unwrap();
                let room = (MAX_OUTPUT - data.0.len()).min(n);
                data.0.extend(&block[..room]);
                data.1.kept = data.0.len();
                data.1.cut |= room < n;
                data.1.received = data
                    .1
                    .received
                    .and_then(|total| total.checked_add(n as u64));
            }
            let _ = done.send(());
        });
        Self { data, end }
    }
    /// 原来不等管道的失败路径只试取快照，不延长等待。
    fn snapshot(&self) -> Option<Pipe> {
        self.data.try_lock().ok().map(|data| data.1)
    }
    /// 程序都结束以后马上就到头了。Linux 上自己另开会话的程序可能还占着，不等它。
    fn finish(self) -> (Vec<u8>, Pipe) {
        let _ = self.end.recv_timeout(Duration::from_secs(1));
        std::mem::take(&mut *self.data.lock().unwrap())
    }
}

/// 空的临时文件夹，用完删掉。
struct Empty(PathBuf);
impl Empty {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("x-run-{}-{id}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            match std::fs::create_dir(&dir) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                made => return made.map(|_| Self(dir)),
            }
        }
    }
}
impl Drop for Empty {
    fn drop(&mut self) {
        // 刚结束的程序可能还占着它一小会儿。
        for _ in 0..20 {
            match std::fs::remove_dir_all(&self.0) {
                Err(e) if e.kind() != ErrorKind::NotFound => {
                    thread::sleep(Duration::from_millis(10))
                }
                _ => return,
            }
        }
    }
}
