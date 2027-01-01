use super::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::ptr::null;
use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_ACP};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// 先设好编码、行宽，再运行传进来的命令。
/// 编码：PowerShell 自己的输出、它读别的程序的输出、`Get-Content` 和 `Set-Content` 都用 UTF-8。
/// 行宽：默认 120 个字，表格会被截断，出错的说明会被折断。
const RUN: &str = "\
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = $OutputEncoding = New-Object Text.UTF8Encoding $false
$PSDefaultParameterValues['*:Encoding'] = 'utf8'
try { $Host.UI.RawUI.BufferSize = New-Object Management.Automation.Host.Size(200, 3000) } catch { }
$x_command = [scriptblock]::Create($env:X_COMMAND)
$env:X_COMMAND = $null
. $x_command";
/// 退出码看最后一句：成功是 0，失败时有程序的退出码就用它。
/// 不用 `exit`，它会丢掉还没打印完的表格。
const END: &str =
    "\n$Host.SetShouldExit($(if ($?) { 0 } elseif ($LASTEXITCODE) { $LASTEXITCODE } else { 1 }))";

fn powershell(script: &str) -> Command {
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let path = PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut c = Command::new(path);
    c.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        script,
    ])
    .stdin(Stdio::null())
    .creation_flags(CREATE_NO_WINDOW);
    c
}

pub fn shell(command: &str) -> Command {
    let mut c = powershell(RUN);
    c.env(COMMAND, format!("{command}{END}"));
    c
}

/// 用 PowerShell 自己的解析器看命令，格式见 `parse.ps1`。
pub fn parse(command: &str) -> Result<String, String> {
    let failed = |why: String| format!("cannot check this command: {why}");
    let done = powershell(include_str!("parse.ps1"))
        .env(COMMAND, command)
        .output()
        .map_err(|e| failed(e.to_string()))?;
    if !done.status.success() || !done.stderr.is_empty() {
        let why = String::from_utf8(done.stderr).unwrap_or_else(|e| decode(e.as_bytes()));
        return Err(failed(why.trim().into()));
    }
    String::from_utf8(done.stdout).map_err(|e| failed(e.to_string()))
}

/// 系统的完整路径写法 `\\?\C:\…`，PowerShell 和很多程序不认。
pub fn plain(folder: &Path) -> PathBuf {
    let text = folder.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.into(),
        _ => folder.into(),
    }
}

pub fn decode(bytes: &[u8]) -> String {
    let len = bytes.len() as i32;
    let mut wide = vec![0u16; bytes.len()];
    let n = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            0,
            bytes.as_ptr(),
            len,
            wide.as_mut_ptr(),
            wide.len() as i32,
        )
    };
    String::from_utf16_lossy(&wide[..n.max(0) as usize])
}

/// 命令和它启动的所有程序。句柄关掉时系统会把它们都结束，进程崩溃也会关句柄。
pub struct Group(OwnedHandle);

pub fn spawn(mut command: Command) -> std::io::Result<(Child, Group)> {
    let group = unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Group(OwnedHandle::from_raw_handle(job))
    };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let set = unsafe {
        SetInformationJobObject(
            group.0.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    };
    if set == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut child = command.spawn()?;
    // PowerShell 要零点几秒才读到命令，来得及先放进组里，它启动的程序都跑不掉。
    if unsafe { AssignProcessToJobObject(group.0.as_raw_handle(), child.as_raw_handle()) } == 0 {
        let e = std::io::Error::last_os_error();
        let _ = child.kill();
        return Err(e);
    }
    Ok((child, group))
}

impl Group {
    pub fn kill(&self, limit: Duration) {
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
        let end = Instant::now() + limit;
        while self.running() && Instant::now() < end {
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn running(&self) -> bool {
        let mut now = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let ok = unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut now).cast(),
                size_of_val(&now) as u32,
                std::ptr::null_mut(),
            )
        };
        ok != 0 && now.ActiveProcesses > 0
    }
}
