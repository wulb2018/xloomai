//! std.system 的共用错误布局和文件夹错误。顺序见 system-folder.xir 与 system-program.xir。
use super::*;
use std::io::ErrorKind as IoKind;
use x_files::{Cause, Detail, Domain, RawCode, Reason, Retry, Source, Unit};

pub(super) fn choice(out: &mut Output, tag: u32) {
    out.u32(tag).record(|_| {});
}

pub(super) fn other(out: &mut Output, name: &'static str) {
    out.u32(19).record(|o| {
        o.string(name);
    });
}

pub(super) fn kind(out: &mut Output, reason: Reason) {
    use Reason::*;
    let tag = match reason {
        Missing | Io(IoKind::NotFound) => 0,
        AlreadyExists | Io(IoKind::AlreadyExists) => 1,
        InvalidPath | Io(IoKind::InvalidFilename) => 2,
        WrongKind | Io(IoKind::NotADirectory | IoKind::IsADirectory) => 3,
        ReadOnly
        | Protected
        | Forbidden
        | PermissionDenied
        | Io(IoKind::PermissionDenied | IoKind::ReadOnlyFilesystem) => 4,
        Busy | Io(IoKind::ResourceBusy | IoKind::ExecutableFileBusy) => 5,
        TooLarge | Io(IoKind::FileTooLarge) => 6,
        InvalidPosition => 8,
        NotText => 11,
        Io(IoKind::UnexpectedEof) => {
            out.u32(12).record(|o| o.0.push(0)); // 没有可用量证据
            return;
        }
        Io(IoKind::WouldBlock) => 13,
        Io(IoKind::NotConnected | IoKind::ConnectionReset | IoKind::ConnectionAborted) => 14,
        Io(IoKind::BrokenPipe) => 15,
        Io(IoKind::TimedOut) => 16,
        RootChanged => return other(out, "root_changed"),
        Io(_) => return other(out, "io"),
        _ => 18,
    };
    choice(out, tag)
}

fn raw(out: &mut Output, code: RawCode) {
    match code {
        RawCode::Value { domain, code } => {
            let domain = match domain {
                Domain::Errno => "errno",
                Domain::Win32 => "win32",
                Domain::NtStatus => "ntstatus",
                Domain::HResult => "hresult",
                _ => return choice(out, 2),
            };
            out.u32(0).record(|o| {
                o.string(domain).i64(u64::from(code));
            });
        }
        RawCode::Absent => choice(out, 1),
        RawCode::Unrecorded => choice(out, 2),
    }
}

fn amount(out: &mut Output, n: Option<u64>) {
    out.option(&n.filter(|v| i64::try_from(*v).is_ok()), |o, v| {
        o.i64(*v);
    });
}

/// SystemErr 的公共字段。只有按字节计量的操作提供请求量和完成量。
pub(super) struct SystemError {
    pub operation: &'static str,
    pub source: Source,
    pub raw: RawCode,
    pub bytes: Option<(Option<u64>, Option<u64>)>,
    pub outcome_known: bool,
    pub retry: Retry,
}

impl SystemError {
    pub fn write(self, out: &mut Output, write_kind: impl FnOnce(&mut Output)) {
        out.record(|o| {
            o.string(self.operation);
            choice(
                o,
                match self.source {
                    Source::System => 0,
                    Source::Policy => 1,
                    Source::Library => 2,
                    Source::Reconstructed => 3,
                    _ => 4,
                },
            );
            write_kind(o);
            raw(o, self.raw);
            if let Some((requested, completed)) = self.bytes {
                o.u32(2).record(|p| {
                    amount(p, requested);
                    amount(p, completed);
                });
            } else {
                choice(o, 0);
            }
            o.0.push(self.outcome_known.into());
            choice(
                o,
                match self.retry {
                    Retry::No => 1,
                    Retry::WhenReady => 2,
                    _ => 0,
                },
            );
        });
    }
}

pub(super) fn failure(detail: Detail) -> Result<Reply, String> {
    let cause = detail
        .failure
        .ok_or("a file operation failed without a structured reason")?;
    let mut out = Output::default();
    out.0.push(1); // Result.err
    SystemError {
        operation: detail.operation,
        source: cause.source,
        raw: cause.raw,
        bytes: (detail.unit == Unit::Bytes).then_some((detail.requested, detail.completed)),
        outcome_known: detail.outcome_known,
        retry: detail.retry,
    }
    .write(&mut out, |o| kind(o, cause.reason));
    Ok(Reply::Done(out.0))
}

/// 参数还没交给文件库。只看固定槽中的长度，避免再次访问超限的字符串或字节。
pub(super) fn arguments(
    member: usize,
    input: &Slot,
    mem: &[u8],
    limit: usize,
) -> Result<Detail, String> {
    let word = |i, offset| {
        input
            .word(mem, i, offset)
            .ok_or("the file argument slots are not complete")
    };
    let (operation, unit, requested) = match member {
        2 => ("fs.list", Unit::Entries, None),
        3 => ("fs.about", Unit::Entries, Some(1)),
        4 => ("fs.read_text", Unit::Bytes, None),
        5 => ("fs.read", Unit::Bytes, Some(word(2, 0)?)),
        6 => ("fs.write", Unit::Bytes, Some(word(1, 8)?)),
        7 => ("fs.append", Unit::Bytes, Some(word(1, 8)?)),
        8 => ("fs.make_folder", Unit::Operations, Some(1)),
        9 => ("fs.rename", Unit::Operations, Some(1)),
        10 => ("fs.remove", Unit::Operations, Some(1)),
        _ => return Err("std.system.Folder has no such file operation".into()),
    };
    let extra = match member {
        5 => 16,
        6 | 7 | 9 => word(1, 8)?.saturating_add(4),
        _ => 0,
    };
    let bytes = word(0, 8)?.saturating_add(4).saturating_add(extra);
    let too_large = bytes > limit as u64;
    Ok(Detail {
        operation,
        unit,
        requested,
        failure: too_large.then_some(Cause {
            source: Source::Library,
            reason: Reason::TooLarge,
            raw: RawCode::Absent,
        }),
        completed: Some(0),
        outcome_known: true,
        retry: Retry::No,
        eof_observed: false,
    })
}

pub(super) fn worker_failed(mut detail: Detail) -> Result<Reply, String> {
    detail.failure = Some(Cause {
        source: Source::Library,
        reason: Reason::Other,
        raw: RawCode::Absent,
    });
    detail.outcome_known = false;
    detail.completed = None;
    detail.retry = Retry::Unknown;
    failure(detail)
}

pub(super) fn output_too_large(mut detail: Detail) -> Result<Reply, String> {
    detail.failure = Some(Cause {
        source: Source::Library,
        reason: Reason::TooLarge,
        raw: RawCode::Absent,
    });
    detail.retry = Retry::No;
    failure(detail)
}
