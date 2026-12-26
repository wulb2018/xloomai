//! 进程调用的内部记录。不包含程序名、参数、环境、目录、管道内容或系统消息。
use super::{Failure, Output};
use std::io::{self, ErrorKind};
use std::process::ExitStatus;
use x_files::{Domain, RawCode, Source};

pub(crate) struct Report {
    pub result: Result<Output, Failure>,
    pub detail: Detail,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Stage {
    Arguments,
    Queue,
    Worker,
    Directory,
    Limit,
    Temporary,
    Start,
    Adopt,
    Wait,
    Finished,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Reason {
    TooLarge,
    InvalidArgument,
    PermissionDenied,
    TimedOut,
    Cancelled,
    Io(ErrorKind),
    Failed,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Cause {
    pub source: Source,
    pub reason: Reason,
    pub raw: RawCode,
}

impl Cause {
    pub fn library(reason: Reason) -> Self {
        Self {
            source: Source::Library,
            reason,
            raw: RawCode::Absent,
        }
    }
    pub fn denied() -> Self {
        Self {
            source: Source::Policy,
            reason: Reason::PermissionDenied,
            raw: RawCode::Absent,
        }
    }
    pub fn io(e: &io::Error) -> Self {
        #[cfg(windows)]
        if let Some(e) = e
            .get_ref()
            .and_then(|v| v.downcast_ref::<crate::win::ResumeError>())
        {
            return Self {
                source: Source::System,
                reason: Reason::Io(ErrorKind::Other),
                raw: RawCode::Value {
                    domain: Domain::NtStatus,
                    code: e.0,
                },
            };
        }
        let Some(code) = e.raw_os_error() else {
            return Self::library(Reason::Io(e.kind()));
        };
        let domain = if cfg!(windows) {
            Domain::Win32
        } else {
            Domain::Errno
        };
        Self {
            source: Source::System,
            reason: Reason::Io(e.kind()),
            raw: RawCode::Value {
                domain,
                code: code as u32,
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Exit {
    Code(u32),
    #[cfg(unix)]
    Signal(i32),
}
impl Exit {
    pub fn compatible(self) -> i32 {
        match self {
            Self::Code(code) => code as i32,
            #[cfg(unix)]
            Self::Signal(n) => 128 + n,
        }
    }
    pub(super) fn observed(status: ExitStatus) -> Option<Self> {
        #[cfg(unix)]
        if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
            return Some(Self::Signal(signal));
        }
        status.code().map(|code| Self::Code(code as u32))
    }
}

/// 非空输入的本地写入证据。未写完且没有错误表示尚未观测到终态。
#[derive(Debug, Clone, Copy)]
pub(crate) struct InputPipe {
    pub requested: u64,
    /// 只计写调用成功返回的字节。没有成功返回时不能由断管推断零。
    pub confirmed: Option<u64>,
    pub failure: Option<Cause>,
}

/// kept 和 cut 是取样时已经保留和已经丢弃的事实。仅 EOF 能确定读到的总量。
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Pipe {
    pub kept: usize,
    /// 包括超过保留量的读取。读取失败仍保留此前确认的前缀。
    pub received: Option<u64>,
    pub cut: bool,
    pub read: Option<u64>,
    pub failure: Option<Cause>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum StopReason {
    Timeout,
    Cancelled,
    AdoptFailed,
    WaitFailed,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Detail {
    pub operation: &'static str,
    pub stage: Stage,
    /// 是否已取得子进程。不能证明程序已运行到用户代码。
    pub started: Option<bool>,
    pub failure: Option<Cause>,
    /// 调用者取消交付。可能与已经观察到的超时、失败或退出同时存在。
    pub cancelled: bool,
    /// 首次要求停止已创建进程的原因，不由终态倒推。
    pub stop: Option<StopReason>,
    pub exit: Option<Exit>,
    pub wait_error: Option<Cause>,
    pub stdin: Option<InputPipe>,
    pub stdout: Option<Pipe>,
    pub stderr: Option<Pipe>,
}

impl Detail {
    pub fn before(stage: Stage, cause: Cause) -> Self {
        Self {
            operation: "process.run",
            stage,
            started: Some(false),
            failure: Some(cause),
            cancelled: false,
            stop: None,
            exit: None,
            wait_error: None,
            stdin: None,
            stdout: None,
            stderr: None,
        }
    }
    pub fn lost_worker() -> Self {
        let mut d = Self::before(
            Stage::Worker,
            Cause {
                source: Source::Unknown,
                reason: Reason::Failed,
                raw: RawCode::Unrecorded,
            },
        );
        d.started = None;
        d
    }
    pub fn cancelled(mut self) -> Self {
        self.cancelled = true;
        self
    }
    pub fn waited(&mut self, status: io::Result<ExitStatus>) {
        match status {
            Ok(status) => self.exit = Exit::observed(status),
            Err(e) => self.wait_error = Some(Cause::io(&e)),
        }
    }
    pub fn failed(self, error: Failure) -> Report {
        Report {
            result: Err(error),
            detail: self,
        }
    }
    pub fn finished(status: ExitStatus, stdout: Pipe, stderr: Pipe) -> Self {
        Self {
            operation: "process.run",
            stage: Stage::Finished,
            started: Some(true),
            failure: None,
            cancelled: false,
            stop: None,
            exit: Exit::observed(status),
            wait_error: None,
            stdin: None,
            stdout: Some(stdout),
            stderr: Some(stderr),
        }
    }
}
