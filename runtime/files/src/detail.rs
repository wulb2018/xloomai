//! 宿主可分开处理兼容回答和不含路径、消息的结构化信息。
use super::{Answer, Error, Request};
use std::io;

/// 只在本地使用 result，错误可含路径或系统文字，成功值可含文件内容。
pub struct Report {
    pub result: Result<Answer, Error>,
    pub detail: Detail,
}

/// 数量和错误来源。没有目标名、偏移量、内容和系统消息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Detail {
    pub operation: &'static str,
    pub failure: Option<Cause>,
    pub unit: Unit,
    pub requested: Option<u64>,
    pub completed: Option<u64>,
    /// 结果是否确定。改变文件的操作失败时，可能已有部分影响。
    pub outcome_known: bool,
    /// 对原请求的建议，不触发重试。
    pub retry: Retry,
    /// 读取实际到达 EOF。读满指定数量或请求零字节都不证明 EOF。
    pub eof_observed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Retry {
    Unknown,
    No,
    WhenReady,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Bytes,
    Entries,
    Operations,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cause {
    pub source: Source,
    pub reason: Reason,
    pub raw: RawCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Source {
    System,
    Policy,
    Library,
    Reconstructed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    InvalidPath,
    InvalidPosition,
    ReadOnly,
    Protected,
    Forbidden,
    RootChanged,
    Missing,
    AlreadyExists,
    WrongKind,
    PermissionDenied,
    Busy,
    NotText,
    TooLarge,
    Io(io::ErrorKind),
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawCode {
    /// 保留原始 32 位，包括 NTSTATUS 的高位。
    Value {
        domain: Domain,
        code: u32,
    },
    Absent,
    Unrecorded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Domain {
    Errno,
    Win32,
    NtStatus,
    HResult,
}

impl Cause {
    pub(super) fn local(source: Source, reason: Reason) -> Self {
        Self {
            source,
            reason,
            raw: RawCode::Absent,
        }
    }

    pub(super) fn system(reason: Reason, domain: Domain, code: u32) -> Self {
        Self {
            source: Source::System,
            reason,
            raw: RawCode::Value { domain, code },
        }
    }
}

impl Detail {
    pub(super) fn new(request: &Request) -> Self {
        use Request::*;
        use Unit::*;
        let (operation, unit, requested) = match request {
            List(_) => ("fs.list", Entries, None),
            About(_) => ("fs.about", Entries, Some(1)),
            ReadText(_) => ("fs.read_text", Bytes, None),
            Read { len, .. } => ("fs.read", Bytes, Some(*len)),
            Write { data, .. } => ("fs.write", Bytes, Some(data.len() as u64)),
            Append { data, .. } => ("fs.append", Bytes, Some(data.len() as u64)),
            MakeFolder(_) => ("fs.make_folder", Operations, Some(1)),
            Rename { .. } => ("fs.rename", Operations, Some(1)),
            Remove(_) => ("fs.remove", Operations, Some(1)),
        };
        Self::begin(operation, unit, requested)
    }

    pub(super) fn begin(operation: &'static str, unit: Unit, requested: Option<u64>) -> Self {
        Self {
            operation,
            unit,
            requested,
            completed: Some(0),
            outcome_known: true,
            retry: Retry::Unknown,
            eof_observed: false,
            failure: None,
        }
    }

    // 从这里开始可能创建父目录、部分写入或改变目标。成功时再确认。
    pub(super) fn changing(&mut self) {
        self.completed = None;
        self.outcome_known = false;
    }

    pub(super) fn failed(mut self, cause: Cause) -> Self {
        self.failure = Some(cause);
        if cause.source == Source::Policy
            || matches!(
                cause.reason,
                Reason::InvalidPath | Reason::InvalidPosition | Reason::TooLarge | Reason::NotText
            )
        {
            self.retry = Retry::No;
        }
        self
    }

    pub(super) fn finish(mut self, result: Checked<Answer>) -> Report {
        let result = match result {
            Ok(answer) => {
                self.outcome_known = true;
                self.completed = match &answer {
                    Answer::List(entries) => Some(entries.len() as u64),
                    Answer::Text(_) | Answer::Bytes(_) => self.completed,
                    Answer::About(_) | Answer::Done => self.requested,
                };
                Ok(answer)
            }
            Err(Failure(error, cause)) => {
                self = self.failed(cause);
                Err(error)
            }
        };
        Report {
            result,
            detail: self,
        }
    }
}

pub(super) struct Failure(pub Error, pub Cause);
pub(super) type Checked<T> = Result<T, Failure>;

impl Failure {
    pub(super) fn policy(error: Error, reason: Reason) -> Self {
        Self(error, Cause::local(Source::Policy, reason))
    }
    pub(super) fn library(error: Error, reason: Reason) -> Self {
        Self(error, Cause::local(Source::Library, reason))
    }
}
