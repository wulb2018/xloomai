//! Host-only authority over one existing local service or scheduled task.
//! No installation, startup changes, remote targets or implicit elevation.
use crate::{
    child::Stop,
    program::{Call, Failure, Program},
};
use std::{path::PathBuf, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UnitKind {
    Service,
    Timer,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UnitAction {
    Inspect,
    Start,
    Stop,
}
pub struct UnitReply {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
}
pub struct ManagedUnit {
    program: Program,
    name: String,
    kind: UnitKind,
    control: bool,
    #[cfg(target_os = "linux")]
    user: bool,
}
impl ManagedUnit {
    /// Windows uses the local machine's service manager or task scheduler.
    /// On Linux the user manager and system manager have distinct scopes.
    pub fn existing(name: &str, kind: UnitKind, user: bool) -> Result<Self, String> {
        if name.is_empty()
            || name.len() > 200
            || name.starts_with(['-', '.'])
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-@".contains(&c))
        {
            return Err("系统单元名称无效".into());
        }
        #[cfg(windows)]
        let path = {
            use std::{ffi::OsString, os::windows::ffi::OsStringExt};
            if user {
                return Err("Windows 不支持 systemd 用户单元".into());
            }
            let mut buf = [0u16; 32768];
            let n = unsafe {
                windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                )
            } as usize;
            if n == 0 || n >= buf.len() {
                return Err("找不到系统目录".into());
            }
            PathBuf::from(OsString::from_wide(&buf[..n])).join(if kind == UnitKind::Timer {
                "schtasks.exe"
            } else {
                "sc.exe"
            })
        };
        #[cfg(target_os = "linux")]
        let path = PathBuf::from("/usr/bin/systemctl");
        let program = Program::open(&path)?;
        #[cfg(target_os = "linux")]
        let program = program.with_environment(if user {
            let dir = format!("/run/user/{}", unsafe { libc::geteuid() });
            vec![("XDG_RUNTIME_DIR".into(), dir.into())]
        } else {
            vec![]
        })?;
        Ok(Self {
            program,
            name: name.into(),
            kind,
            control: false,
            #[cfg(target_os = "linux")]
            user,
        })
    }
    /// Explicitly allow the host to start or stop this one unit.
    pub fn with_control(mut self) -> Self {
        self.control = true;
        self
    }
    pub fn perform(&self, action: UnitAction, limit: Duration) -> Result<UnitReply, String> {
        if action != UnitAction::Inspect && !self.control {
            return Err("未授权控制系统单元".into());
        }
        if limit.is_zero() || limit > Duration::from_secs(60) {
            return Err("管理时限无效".into());
        }
        #[cfg(windows)]
        let args = match self.kind {
            UnitKind::Service => vec![
                match action {
                    UnitAction::Inspect => "query",
                    UnitAction::Start => "start",
                    UnitAction::Stop => "stop",
                }
                .into(),
                self.name.clone(),
            ],
            UnitKind::Timer => vec![
                match action {
                    UnitAction::Inspect => "/Query",
                    UnitAction::Start => "/Run",
                    UnitAction::Stop => "/End",
                }
                .into(),
                "/TN".into(),
                self.name.clone(),
            ],
        };
        #[cfg(target_os = "linux")]
        let mut args = vec![
            if self.user { "--user" } else { "--system" }.into(),
            "--no-pager".into(),
            "--no-ask-password".into(),
            match action {
                UnitAction::Inspect => "show",
                UnitAction::Start => "start",
                UnitAction::Stop => "stop",
            }
            .into(),
            format!(
                "{}.{}",
                self.name,
                if self.kind == UnitKind::Service {
                    "service"
                } else {
                    "timer"
                }
            ),
        ];
        #[cfg(target_os = "linux")]
        if action == UnitAction::Inspect {
            args.insert(1, "--property=LoadState,ActiveState,SubState".into());
        }
        let call = Call {
            args,
            folder: None,
            input: vec![],
            limit,
        };
        match self.program.run(call, &Stop::default()).result {
            Ok(o) => Ok(UnitReply {
                code: o.code,
                stdout: o.out,
                stderr: o.err,
                truncated: o.is_cut,
            }),
            Err(Failure::Denied(s) | Failure::Failed(s)) => Err(s),
            Err(Failure::Timeout) => Err("管理请求超时，执行状态待核实".into()),
        }
    }
}
