//! 参数和结果的中间格式，同远程调用（remote.md 第 5 节），由 `Codec` 按布局读写线的内存。
use super::super::bytes::{Input, Output};
use crate::project::{Answer, Change, Failure, Problem, Request};

pub(super) fn request(member: usize, data: &[u8]) -> Option<Request> {
    let mut input = Input::new(data);
    Some(match member {
        0 => Request::List,
        1 => Request::Read(input.string()?),
        2 => {
            let n = input.count()?;
            let mut change = || {
                input.count()?; // 记录的长度
                Some(Change {
                    path: input.string()?,
                    text: input.option()?,
                    base: input.option()?,
                })
            };
            Request::Write((0..n).map(|_| change()).collect::<Option<_>>()?)
        }
        3 => Request::Check,
        4 => Request::Test,
        5 => Request::Build,
        _ => return None,
    })
}

fn put_problems<'a>(out: &'a mut Output, all: &[Problem]) -> &'a mut Output {
    out.list(all, |o, p| {
        o.string(&p.file).u32(p.line).u32(p.col).string(&p.code);
        o.0.push(p.warning.into());
        o.string(&p.message)
            .option(&p.hint, |o, h| {
                o.string(h);
            })
            .option(&p.fix, |o, f| {
                o.record(|o| {
                    o.u32(f.line).u32(f.col).u32(f.len).string(&f.replace);
                })
            });
    })
}

pub(super) fn answer(answer: &Result<Answer, Failure>) -> Vec<u8> {
    let mut out = Output::default();
    let answer = match answer {
        Ok(answer) => answer,
        Err(e) => {
            out.0.push(1);
            failure(&mut out, e);
            return out.0;
        }
    };
    out.0.push(0);
    match answer {
        Answer::List(all) => {
            out.list(all, |o, e| {
                o.string(&e.path).i64(e.size).string(&e.rev);
            });
        }
        Answer::Read { text, rev } => out.record(|o| {
            o.string(text).string(rev);
        }),
        Answer::Write => {}
        Answer::Check(problems) => {
            put_problems(&mut out, problems);
        }
        Answer::Test {
            problems,
            passed,
            failures,
        } => out.record(|o| {
            put_problems(o, problems)
                .i64(*passed)
                .list(failures, |o, f| {
                    o.string(&f.name)
                        .string(&f.file)
                        .u32(f.line)
                        .string(&f.text);
                });
        }),
        Answer::Build { problems, images } => out.record(|o| {
            put_problems(o, problems).list(images, |o, (name, path)| {
                o.string(name).string(path);
            });
        }),
    }
    out.0
}

fn failure(out: &mut Output, e: &Failure) {
    let (tag, text) = match e {
        Failure::BadPath(p) => (0, Some(p)),
        Failure::Missing(p) => (1, Some(p)),
        Failure::Stale(p) => (2, Some(p)),
        Failure::NotText(p) => (3, Some(p)),
        Failure::TooLarge(p) => (4, Some(p)),
        Failure::Denied(p) => (5, Some(p)),
        Failure::Timeout => (6, None),
        Failure::Failed(p) => (7, Some(p)),
    };
    out.u32(tag).record(|o| {
        if let Some(text) = text {
            o.string(text);
        }
    });
}
