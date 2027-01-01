//! 运行一条命令，给 IDE 的智能体用。Windows 用系统自带的 PowerShell 5.1，别的系统用 `sh`。
mod output;
mod parse;
mod rules;
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(windows), path = "unix.rs")]
mod system;

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

pub use rules::{refuse, warns};

/// 命令从这个环境变量传进去，不用管引号怎么写。
const COMMAND: &str = "X_COMMAND";
/// Windows 上一个环境变量最长 32767 个 UTF-16 单元，留一点给结尾加的那行。
const LONGEST: usize = 32_000;
/// 停下时最多等这么久，正常只要几毫秒。
const STOP: Duration = Duration::from_secs(2);

/// 一条正在运行或者已经结束的命令。丢掉它，命令和它启动的所有程序都结束；
/// 用它的程序自己崩溃时也一样。
pub struct Job {
    group: system::Group,
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    unread: output::Unread,
    /// 一共收到多少字节。
    received: u64,
    /// 输出不会再有了。
    closed: bool,
    code: Option<i32>,
}

impl Job {
    /// 在这个文件夹里开始运行。马上返回，不等它做完。
    /// 命令读不到输入，名字里带 KEY、TOKEN、SECRET、PASSWORD 的环境变量它也看不到。
    pub fn start(command: &str, folder: &Path) -> Result<Self, String> {
        check_length(command)?;
        if !folder.is_dir() {
            return Err(format!("there is no such folder: {}", folder.display()));
        }
        let failed = |e: std::io::Error| format!("cannot run the command: {e}");
        // 标准输出和错误用同一根管道，先后顺序才不会乱。
        let (mut out, write) = std::io::pipe().map_err(failed)?;
        let mut shell = system::shell(command);
        hide_secrets(&mut shell);
        shell
            .current_dir(system::plain(folder))
            .stdout(write.try_clone().map_err(failed)?)
            .stderr(write);
        let (child, group) = system::spawn(shell).map_err(failed)?;
        let shared = Arc::new(Shared::default());
        let mine = shared.clone();
        thread::spawn(move || {
            let mut block = vec![0; 1 << 16];
            while let Ok(n @ 1..) = out.read(&mut block) {
                let mut st = mine.lock();
                st.unread.push(&block[..n]);
                st.received += n as u64;
            }
            mine.lock().closed = true;
            mine.changed.notify_all();
        });
        let mine = shared.clone();
        let command = command.to_lowercase();
        thread::spawn(move || mine.watch(child, &command));
        Ok(Self { group, shared })
    }

    /// 上次读过以后的新输出，标准输出和错误按先后混在一起。没有新的是空的。
    /// 太多时留最前和最后，中间写明省略了多少。
    pub fn read(&self) -> String {
        self.shared.lock().unread.take()
    }

    /// 等它结束，最多等这么久。`Some(退出码)` 是结束了，输出也都收齐了；`None` 是还在运行。
    /// 它留在后台的程序不算，那些程序的输出接着用 [`Job::read`] 读。
    pub fn wait(&self, limit: Duration) -> Option<i32> {
        let running = |st: &mut State| st.code.is_none();
        let waited = self
            .shared
            .changed
            .wait_timeout_while(self.shared.lock(), limit, running);
        waited.unwrap_or_else(|e| e.into_inner()).0.code
    }

    /// 结束它和它启动的所有程序。返回时都已经结束了。
    pub fn stop(&self) {
        self.group.kill(STOP);
        self.wait(STOP);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn watch(&self, mut child: Child, command: &str) {
        let code = child.wait().map_or(1, |s| exit_code(s, command));
        // 剩下的输出收齐再说结束了。它留在后台的程序还占着管道时等不到头，没有新的就算齐了。
        let end = Instant::now() + Duration::from_secs(1);
        let mut st = self.lock();
        while !st.closed && Instant::now() < end {
            let before = st.received;
            let quiet = Duration::from_millis(100);
            st = match self.changed.wait_timeout_while(st, quiet, |s| !s.closed) {
                Ok((st, _)) => st,
                Err(e) => e.into_inner().0,
            };
            if st.received == before {
                break;
            }
        }
        st.code = Some(code);
        self.changed.notify_all();
    }
}

fn exit_code(status: ExitStatus, command: &str) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + signal;
    }
    let code = status.code().unwrap_or(1);
    // `git log | select -First 3`：够 3 行以后 PowerShell 强行结束前面的程序，它的退出码是 -1，不算失败。
    let cut =
        cfg!(windows) && code == -1 && command.contains("select") && command.contains("-first");
    if cut {
        0
    } else {
        code
    }
}

fn check_length(command: &str) -> Result<(), String> {
    if command.contains('\0') {
        return Err("the command has a character that cannot be used".into());
    }
    if command.encode_utf16().count() > LONGEST {
        return Err("the command is too long; save the content to a file first".into());
    }
    Ok(())
}

/// 别的环境变量照用户的给，代理设置也在里面。
fn hide_secrets(command: &mut Command) {
    for (name, _) in std::env::vars_os() {
        let upper = name.to_string_lossy().to_uppercase();
        if ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD"]
            .iter()
            .any(|w| upper.contains(w))
        {
            command.env_remove(name);
        }
    }
}
