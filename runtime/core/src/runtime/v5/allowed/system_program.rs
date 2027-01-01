//! std.system.Program@1。只按实际观察到的终态编码，旧 I32 退出码不能还原信号。
use super::system::{choice, kind, other, SystemError};
use super::{Output, Reply};
use crate::program::{Cause, Detail, Exit, Reason, Report, Stage};
use x_files::Retry;

pub(super) fn status(out: &mut Output, exit: Option<Exit>) {
    match exit {
        Some(Exit::Code(code)) => out.u32(0).record(|o| {
            o.i64(u64::from(code));
        }),
        #[cfg(unix)]
        Some(Exit::Signal(number)) => out.u32(1).record(|o| {
            o.0.extend(number.to_le_bytes());
        }),
        None => choice(out, 2),
    }
}

fn phase(d: &Detail) -> u32 {
    match d.stage {
        Stage::Worker if d.started.is_none() => 5,
        Stage::Arguments | Stage::Queue | Stage::Limit | Stage::Worker => 0,
        Stage::Directory | Stage::Temporary => 1,
        Stage::Start | Stage::Adopt => 2,
        Stage::Wait => 3,
        Stage::Finished => 4, // 有结果，交付时才失败
    }
}

pub(super) fn failure(d: &Detail, cause: Cause) -> Reply {
    let mut out = Output::default();
    out.0.push(1);
    out.record(|o| {
        let retry = match cause.reason {
            Reason::InvalidArgument
            | Reason::TooLarge
            | Reason::PermissionDenied
            | Reason::TimedOut
            | Reason::Cancelled => Retry::No,
            Reason::Io(_) | Reason::Failed => Retry::Unknown,
        };
        SystemError {
            operation: d.operation,
            source: cause.source,
            raw: cause.raw,
            bytes: None,
            outcome_known: d.started == Some(false),
            retry,
        }
        .write(o, |o| match cause.reason {
            Reason::InvalidArgument => other(o, "invalid_argument"),
            Reason::PermissionDenied => choice(o, 4),
            Reason::TooLarge => choice(o, 6),
            Reason::TimedOut => choice(o, 16),
            Reason::Cancelled => choice(o, 17),
            Reason::Failed => choice(o, 18),
            Reason::Io(std::io::ErrorKind::Unsupported)
                if matches!(d.operation, "sessions.open" | "jobs.start") =>
            {
                other(o, "unsupported")
            }
            Reason::Io(io) => kind(o, x_files::Reason::Io(io)),
        });
        choice(o, phase(d));
        match d.started {
            Some(false) => choice(o, 0),
            Some(true) => o.u32(1).record(|o| status(o, d.exit)),
            None => choice(o, 2),
        }
    });
    Reply::Done(out.0)
}

pub(super) fn answer(report: Report, limit: usize) -> Result<Reply, String> {
    let d = report.detail;
    let Ok(result) = report.result else {
        let cause = d
            .failure
            .ok_or("a program call failed without a structured reason")?;
        return Ok(failure(&d, cause));
    };
    let mut out = Output::default();
    out.0.push(0);
    out.record(|o| {
        status(o, d.exit);
        o.bytes(&result.out).bytes(&result.err);
        o.0.push(d.stdout.is_some_and(|p| p.cut).into());
        o.0.push(d.stderr.is_some_and(|p| p.cut).into());
    });
    if out.0.len() > limit {
        return Ok(failure(&d, Cause::library(Reason::TooLarge)));
    }
    Ok(Reply::Done(out.0))
}
