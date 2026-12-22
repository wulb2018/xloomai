//! 成员的参数和结果，换成 `x_files` 的请求和回答。
use super::super::bytes::{Input, Output};
use x_files::{Answer, Entry, Error, Request};

pub(super) enum Asked {
    Place,
    CanWrite,
    Files(Request),
}

/// 外层没有值是参数读不出来，里层的错误是线写错了。
pub(super) fn request(member: usize, data: &[u8]) -> Option<Result<Asked, String>> {
    let mut input = Input::new(data);
    let request = match member {
        0 => return Some(Ok(Asked::Place)),
        1 => return Some(Ok(Asked::CanWrite)),
        2 => Request::List(input.string()?),
        3 => Request::About(input.string()?),
        4 => Request::ReadText(input.string()?),
        5 => {
            let path = input.string()?;
            let (start, len) = (input.i64()?, input.i64()?);
            let (Ok(start), Ok(len)) = (start.try_into(), len.try_into()) else {
                return Some(Err(format!(
                    "read 的 start、len 不能是负数，这里是 {start}、{len}"
                )));
            };
            Request::Read { path, start, len }
        }
        6 => Request::Write {
            path: input.string()?,
            data: input.bytes()?,
        },
        7 => Request::Append {
            path: input.string()?,
            data: input.bytes()?,
        },
        8 => Request::MakeFolder(input.string()?),
        9 => Request::Rename {
            path: input.string()?,
            to: input.string()?,
        },
        10 => Request::Remove(input.string()?),
        _ => return None,
    };
    Some(Ok(Asked::Files(request)))
}

pub(super) fn text(s: &str) -> Vec<u8> {
    let mut out = Output::default();
    out.string(s);
    out.0
}

pub(super) fn answer(answer: &Result<Answer, Error>) -> Vec<u8> {
    let mut out = Output::default();
    out.0.push(answer.is_err().into());
    let entry = |o: &mut Output, e: &Entry| {
        o.string(&e.path);
        o.0.push(e.is_folder.into());
        o.i64(e.size)
            .record(|o| o.0.extend(e.modified.to_le_bytes()));
    };
    match answer {
        Ok(Answer::List(all)) => {
            out.list(all, entry);
        }
        Ok(Answer::About(e)) => out.record(|o| entry(o, e)),
        Ok(Answer::Text(s)) => {
            out.string(s);
        }
        Ok(Answer::Bytes(b)) => {
            out.bytes(b);
        }
        Ok(Answer::Done) => {}
        Err(e) => {
            let (tag, text) = match e {
                Error::BadPath(p) => (0, p),
                Error::Missing(p) => (1, p),
                Error::Exists(p) => (2, p),
                Error::WrongKind(p) => (3, p),
                Error::NotText(p) => (4, p),
                Error::TooLarge(p) => (5, p),
                Error::Denied(p) => (6, p),
                Error::Busy(p) => (7, p),
                Error::Failed(why) => (8, why),
            };
            out.u32(tag).record(|o| {
                o.string(text);
            })
        }
    }
    out.0
}
