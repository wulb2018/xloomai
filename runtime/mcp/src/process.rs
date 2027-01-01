//! 启动别人的程序，用完以后连同它启动的程序一起结束。

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
};

/// 别人的程序只看得到运行需要的环境变量。IDE 自己的（可能有 key）不给它，要给什么由用户写在设置里。
const PASS: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TERM",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "TEMP",
    "TMP",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
    // Windows
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "USERNAME",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "CommonProgramFiles",
    "PUBLIC",
    "OS",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    // 联网时跟着用户的代理和证书走
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

// 旧入口和审批快照共用顺序、大小写和缺失规则。
fn inherited() -> impl Iterator<Item = (&'static str, Option<OsString>)> {
    // Windows 不区分大小写。Linux 还保留小写代理变量。
    #[cfg(windows)]
    let extra: &[&str] = &[];
    #[cfg(not(windows))]
    let extra = &["http_proxy", "https_proxy", "all_proxy", "no_proxy"];
    PASS.iter()
        .chain(extra)
        .map(|&key| (key, std::env::var_os(key)))
}

/// 受信宿主的本机 stdio 启动快照。含敏感原始值，不实现 Debug 或序列化。
/// 仅用于本地审批和启动，不得交给模型或写入日志。
pub struct StdioContext {
    cwd: PathBuf,
    variables: Vec<(&'static str, Option<OsString>)>,
}

impl StdioContext {
    /// 只读取允许继承的变量，保留缺失与显式空值的区别。
    pub fn capture() -> std::io::Result<Self> {
        Ok(Self {
            cwd: std::env::current_dir()?,
            variables: inherited().collect(),
        })
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// 固定顺序，原生字符串。仅 Some 的条目传给子进程。
    pub fn variables(&self) -> impl ExactSizeIterator<Item = (&'static str, Option<&OsStr>)> {
        self.variables.iter().map(|(k, v)| (*k, v.as_deref()))
    }

    pub(super) fn command(&self, name: &str, args: &[String]) -> Result<Command, String> {
        let path = Path::new(name);
        if !path.is_absolute() {
            return Err("a verified start needs an absolute path".into());
        }
        #[cfg(windows)]
        if name.as_bytes().get(1) != Some(&b':')
            || name[2..].contains(':')
            || !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
        {
            return Err(
                "a verified start needs an absolute path to an .exe with a drive letter".into(),
            );
        }
        let mut c = prepared(path, args);
        c.current_dir(self.cwd());
        c.envs(
            self.variables()
                .filter_map(|(key, value)| value.map(|v| (key, v))),
        );
        Ok(c)
    }
}

fn prepared(path: &Path, args: &[String]) -> Command {
    let mut c = Command::new(path);
    c.args(args)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    c
}

pub fn command(name: &str, args: &[String], env: &[(String, String)]) -> Result<Command, String> {
    let path = env
        .iter()
        .find(|(k, _)| k == "PATH" || cfg!(windows) && k.eq_ignore_ascii_case("PATH"))
        .map(|(_, v)| v.into())
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_default();
    let mut c = prepared(&find(name, &path).ok_or_else(|| missing(name))?, args);
    for (key, value) in inherited() {
        if let Some(value) = value {
            c.env(key, value);
        }
    }
    c.envs(env.iter().map(|(k, v)| (k, v)));
    Ok(c)
}

fn missing(name: &str) -> String {
    let short = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let hint = match short.trim_end_matches(".exe").trim_end_matches(".cmd") {
        "npx" | "node" | "npm" => "; install Node.js first",
        "uvx" | "uv" => "; install uv first",
        "python" | "python3" => "; install Python first",
        "docker" => "; install Docker first",
        _ => "; it may not be installed, or it is not in PATH",
    };
    format!("program `{name}` not found{hint}")
}

pub fn failed(name: &str, e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => missing(name),
        std::io::ErrorKind::InvalidInput => format!(
            "cannot start {name}: an argument contains characters that cannot be passed to it"
        ),
        _ => format!("cannot start {name}: {e}"),
    }
}

/// `npx` 这样的命令在 Windows 上其实是 `npx.cmd`，系统自己只会找 `.exe`。
#[cfg(windows)]
fn find(name: &str, path: &OsStr) -> Option<PathBuf> {
    let kinds = ["com", "exe", "bat", "cmd"];
    let look = |base: PathBuf| {
        let known = base
            .extension()
            .is_some_and(|e| kinds.iter().any(|k| e.eq_ignore_ascii_case(k)));
        if known && base.is_file() {
            return Some(base);
        }
        kinds.iter().find_map(|k| {
            let mut full = base.clone().into_os_string();
            full.push(".");
            full.push(k);
            Some(PathBuf::from(full)).filter(|p| p.is_file())
        })
    };
    if name.contains(['/', '\\']) {
        return look(name.into());
    }
    std::env::split_paths(path)
        .filter(|d| d.is_absolute())
        .find_map(|d| look(d.join(name)))
}

#[cfg(not(windows))]
fn find(name: &str, _: &OsStr) -> Option<PathBuf> {
    Some(name.into())
}

/// 程序写出来的文字。Windows 上有些程序（例如 cmd）不用 UTF-8，用系统的编码。
pub fn text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.into(),
        Err(_) => local(bytes).unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned()),
    }
}

#[cfg(windows)]
fn local(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP};
    let mut wide = vec![0u16; bytes.len()];
    // SAFETY: 两段内存的长度都如实给出，结果不会比字节数更多。
    let n = unsafe {
        MultiByteToWideChar(
            CP_OEMCP,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            wide.as_mut_ptr(),
            wide.len() as i32,
        )
    };
    (n > 0).then(|| String::from_utf16_lossy(&wide[..n as usize]))
}

#[cfg(not(windows))]
fn local(_: &[u8]) -> Option<String> {
    None
}

/// 一个程序和它启动的所有程序。IDE 意外退出时也跟着结束。
#[cfg(windows)]
pub struct Tree(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: 句柄可以在任何线程上使用。
#[cfg(windows)]
unsafe impl Send for Tree {}

#[cfg(windows)]
impl Tree {
    pub fn prepare(c: &mut Command) {
        use std::os::windows::process::CommandExt;
        c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }

    pub fn adopt(child: &Child) -> std::io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;
        // SAFETY: 句柄由本进程持有，info 的类型和长度与查询的种类一致。
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let tree = Self(job);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of_val(&info) as u32;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size,
            ) == 0
                || AssignProcessToJobObject(job, child.as_raw_handle()) == 0
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(tree)
        }
    }

    pub fn kill(&self) {
        // SAFETY: 句柄在丢弃以前有效。
        unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.0, 1) };
    }

    /// 终止 Job 返回成功也不表示其中已没有活动进程。
    pub fn empty(&self) -> std::io::Result<bool> {
        use windows_sys::Win32::System::JobObjects::*;
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: 持有 Job，输出结构及大小与查询类别一致。
        let ok = unsafe {
            QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(info.ActiveProcesses == 0)
        }
    }

    /// 结束了没有。结束时把它留下的程序也结束。
    pub fn settle(&self, child: &mut Child) -> std::io::Result<Option<ExitStatus>> {
        let status = child.try_wait()?;
        if status.is_some() {
            self.kill();
        }
        Ok(status)
    }
}

#[cfg(windows)]
impl Drop for Tree {
    fn drop(&mut self) {
        // SAFETY: 句柄只在这里关一次。
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(target_os = "linux")]
pub struct Tree(libc::pid_t);

#[cfg(target_os = "linux")]
impl Tree {
    /// 调用 `spawn` 的线程要一直活到程序结束：那个线程一结束，系统就会结束程序。
    pub fn prepare(c: &mut Command) {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
        // SAFETY: prctl 可以在 fork 之后、exec 之前调用。
        unsafe {
            c.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
    }

    pub fn adopt(child: &Child) -> std::io::Result<Self> {
        Ok(Self(child.id() as _))
    }

    pub fn kill(&self) {
        // SAFETY: 组长还没有回收，所以这个编号不会是别人的。
        unsafe { libc::killpg(self.0, libc::SIGKILL) };
    }

    /// 组长回收后只查询。不向可能复用的进程组号发送终止信号。
    pub fn empty(&self) -> std::io::Result<bool> {
        // SAFETY: pid 为启动时创建的正进程组号，信号 0 只检查存在性及权限。
        if unsafe { libc::killpg(self.0, 0) } == 0 {
            return Ok(false);
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ESRCH) {
            Ok(true)
        } else {
            Err(err)
        }
    }

    /// 结束了没有。先结束组里剩下的，再回收组长。
    pub fn settle(&self, child: &mut Child) -> std::io::Result<Option<ExitStatus>> {
        // SAFETY: info 在调用期间有效，WNOWAIT 不回收。
        let exited = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            let how = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
            if libc::waitid(libc::P_PID, self.0 as _, &mut info, how) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            info.si_pid() != 0
        };
        if !exited {
            return Ok(None);
        }
        self.kill();
        child.wait().map(Some)
    }
}
