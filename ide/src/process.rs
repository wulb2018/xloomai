//! 启动 `x` 和 `xhost`。它们和 IDE 放在同一个目录里。

use std::{path::PathBuf, process::Stdio, sync::OnceLock, time::Duration};

use tokio::process::{Child, Command};

static TOOLS: OnceLock<PathBuf> = OnceLock::new();

/// 应用带着自己的一份工具，启动时放到磁盘上，以后都用它。
pub fn use_tools(dir: PathBuf) {
    let _ = TOOLS.set(dir);
}

/// 找和 IDE 放在一起的程序。开发时用环境变量 `XIDE_BIN` 指到别的目录。
pub fn tool(name: &str) -> PathBuf {
    let beside = || std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from));
    let given = || std::env::var_os("XIDE_BIN").map(PathBuf::from);
    let dir = TOOLS.get().cloned().or_else(given).or_else(beside);
    dir.unwrap_or_default().join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// 准备一条命令：不弹出黑窗口，IDE 的环境变量只传运行需要的几个。
pub fn command(name: &str) -> Command {
    let mut c = Command::new(tool(name));
    c.env_clear().kill_on_drop(true).stdin(Stdio::null());
    for key in ["SystemRoot", "TEMP", "TMP", "PATH", "HOME", "USERPROFILE", "LOCALAPPDATA"] {
        if let Some(value) = std::env::var_os(key) {
            c.env(key, value);
        }
    }
    // xhost 联网时跟着用户的代理设置走。
    for key in ["HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "ALL_PROXY"] {
        if let Some(value) = std::env::var_os(key) {
            c.env(key, value);
        }
    }
    #[cfg(windows)]
    c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    c
}

/// 启动失败时给用户看的原因。
pub fn start_failed(name: &str, e: std::io::Error) -> String {
    let path = tool(name);
    if e.kind() == std::io::ErrorKind::NotFound {
        format!("找不到 {}，它应该和 IDE 放在一起", path.display())
    } else {
        format!("启动不了 {}：{e}", path.display())
    }
}

pub struct Output {
    pub ok: bool,
    /// 怎么结束的，例如 `exit code: 1`。
    pub status: String,
    pub out: String,
    pub err: String,
}

/// 运行一条命令，等它结束。超时或者丢掉这个 future，它和它启动的程序都会结束。
pub async fn run(name: &str, mut c: Command, limit: Duration) -> Result<Output, String> {
    let child = c
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| start_failed(name, e))?;
    let _group = Group::of(&child);
    let done = tokio::time::timeout(limit, child.wait_with_output())
        .await
        .map_err(|_| format!("运行了 {} 秒还没结束，已经停掉", limit.as_secs()))?
        .map_err(|e| format!("运行 {name} 时出错：{e}"))?;
    Ok(Output {
        ok: done.status.success(),
        status: done.status.to_string(),
        out: String::from_utf8_lossy(&done.stdout).into_owned(),
        err: String::from_utf8_lossy(&done.stderr).into_owned(),
    })
}

/// 一个程序和它启动的所有程序。丢掉它就全部结束，IDE 自己崩溃时也一样，不会留下没人管的程序。
#[cfg(windows)]
pub struct Group(isize);

#[cfg(windows)]
impl Group {
    pub fn of(child: &Child) -> Option<Self> {
        use windows_sys::Win32::System::JobObjects::*;
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let group = Self(job as isize);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            );
            AssignProcessToJobObject(job, child.raw_handle()?);
            Some(group)
        }
    }
}

#[cfg(windows)]
impl Drop for Group {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0 as _) };
    }
}

#[cfg(not(windows))]
pub struct Group;

#[cfg(not(windows))]
impl Group {
    pub fn of(_: &Child) -> Option<Self> {
        None
    }
}
