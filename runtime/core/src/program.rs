//! 运行用户放行的一个程序（spec/fs.md 第 5 节）。都是阻塞的，和线的交界在 `runtime/v5/allowed`。
use crate::child::Stop;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// 标准输出、标准错误各最多留多少。
const MAX_OUTPUT: usize = 16 << 20;
/// 最多运行多久。
const LONGEST: Duration = Duration::from_secs(3600);

/// 用户放行的一个程序。
pub(crate) struct Program(PathBuf);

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
            return Err(format!("{shown} 不是程序的完整路径"));
        }
        // 不换成链接指向的位置：有的程序看自己是从哪里启动的，例如 Python 的虚拟环境。
        let path = std::path::absolute(path).map_err(|e| format!("打不开程序 {shown}：{e}"))?;
        let info = path.metadata();
        let info = info.map_err(|e| format!("打不开程序 {shown}：{e}"))?;
        if !info.is_file() {
            return Err(format!("{shown} 不是程序"));
        }
        if path.to_str().is_none() {
            return Err(format!("{shown} 的名字里有不能显示的字符"));
        }
        #[cfg(windows)]
        {
            let kind = path.extension().unwrap_or_default().to_ascii_lowercase();
            if kind == "bat" || kind == "cmd" {
                return Err(format!(
                    "{shown} 是批处理文件，参数会被当成命令，不能放行，请放行它运行的那个程序"
                ));
            }
            if kind != "exe" && kind != "com" {
                return Err(format!("{shown} 不是程序，要以 .exe 结尾"));
            }
        }
        #[cfg(unix)]
        if std::os::unix::fs::PermissionsExt::mode(&info.permissions()) & 0o111 == 0 {
            return Err(format!("{shown} 没有运行的权限"));
        }
        Ok(Self(path))
    }
    pub fn place(&self) -> String {
        self.0.to_string_lossy().into()
    }

    /// 运行一次，等它结束。返回时它和它启动的程序都已经结束，包括它留在后台的。
    pub fn run(&self, call: Call, stop: &Stop) -> Result<Output, Failure> {
        if call.limit.is_zero() {
            return Err(Failure::Timeout);
        }
        if call.args.iter().any(|a| a.contains('\0')) {
            return Err(Failure::Failed("参数里不能有编号为 0 的字符".into()));
        }
        let mut empty = None;
        let folder = match call.folder {
            Some(folder) => folder,
            None => {
                let made = Empty::new();
                let made = made.map_err(|e| Failure::Failed(format!("建不了临时文件夹：{e}")))?;
                empty.insert(made).0.clone()
            }
        };
        let mut command = Command::new(&self.0);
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
        hide_secrets(&mut command);
        let started = Instant::now();
        let mut child = match stop.start(&mut command) {
            Ok(Some(child)) => child,
            Ok(None) => return Err(Failure::Failed("已取消".into())),
            Err(e) => return Err(self.refused(&e)),
        };
        if let Some(mut pipe) = child.stdin.take() {
            // 它可以不读完就结束。
            thread::spawn(move || pipe.write_all(&call.input));
        }
        let out = Kept::from(child.stdout.take().unwrap());
        let err = Kept::from(child.stderr.take().unwrap());
        let limit = call.limit.min(LONGEST);
        let status = loop {
            match stop.settle(&mut child) {
                Ok(Some(status)) => break status,
                Err(e) => {
                    stop.now();
                    return Err(Failure::Failed(format!("等不到 {}：{e}", self.place())));
                }
                Ok(None) => {}
            }
            let past = started.elapsed();
            if past >= limit {
                stop.now();
                while matches!(stop.settle(&mut child), Ok(None)) {
                    thread::sleep(Duration::from_millis(1));
                }
                return Err(Failure::Timeout);
            }
            // 短的很快就知道，长的不用一直看。
            let pause = (past / 10).clamp(Duration::from_millis(1), Duration::from_millis(50));
            thread::sleep(pause.min(limit - past));
        };
        let ((out, a), (err, b)) = (out.finish(), err.finish());
        Ok(Output {
            code: exit_code(status),
            out,
            err,
            is_cut: a || b,
        })
    }

    fn refused(&self, e: &io::Error) -> Failure {
        /// 要管理员才能运行；杀毒软件不让运行。
        const BLOCKED: [i32; 3] = [740, 225, 1260];
        let place = self.place();
        let blocked = cfg!(windows) && e.raw_os_error().is_some_and(|c| BLOCKED.contains(&c));
        if e.kind() == ErrorKind::PermissionDenied || blocked {
            return Failure::Denied(format!("系统不让运行 {place}：{e}"));
        }
        if !self.0.is_file() {
            return Failure::Failed(format!("没有这个程序了：{place}"));
        }
        Failure::Failed(format!("运行不了 {place}：{e}"))
    }
}

fn exit_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + signal;
    }
    status.code().unwrap_or(1)
}

/// 别的环境变量照用户的给，代理设置也在里面。
fn hide_secrets(command: &mut Command) {
    for (name, _) in std::env::vars_os() {
        let upper = name.to_string_lossy().to_uppercase();
        let secret = ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD"];
        if secret.iter().any(|w| upper.contains(w)) {
            command.env_remove(name);
        }
    }
}

/// 一边运行一边收下来的输出，满了以后的读出来丢掉，免得程序停在写上。
struct Kept {
    /// 收到的，和有没有丢掉的。
    data: Arc<Mutex<(Vec<u8>, bool)>>,
    end: mpsc::Receiver<()>,
}
impl Kept {
    fn from(mut pipe: impl Read + Send + 'static) -> Self {
        let data = Arc::<Mutex<(Vec<u8>, bool)>>::default();
        let (done, end) = mpsc::channel();
        let mine = data.clone();
        thread::spawn(move || {
            let mut block = vec![0; 1 << 16];
            loop {
                let n = match pipe.read(&mut block) {
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                let mut data = mine.lock().unwrap();
                let room = (MAX_OUTPUT - data.0.len()).min(n);
                data.0.extend(&block[..room]);
                data.1 |= room < n;
            }
            let _ = done.send(());
        });
        Self { data, end }
    }
    /// 程序都结束以后马上就到头了。Linux 上自己另开会话的程序可能还占着，不等它。
    fn finish(self) -> (Vec<u8>, bool) {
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
