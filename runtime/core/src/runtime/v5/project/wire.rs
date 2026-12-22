//! 参数和结果的中间格式，同远程调用（remote.md 第 5 节），由 `Codec` 按布局读写线的内存。
use crate::project::{Answer, Change, Failure, Problem, Request};

struct Input<'a>(&'a [u8]);
impl<'a> Input<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn count(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }
    fn string(&mut self) -> Option<String> {
        let n = self.count()?;
        String::from_utf8(self.take(n)?.into()).ok()
    }
    fn option(&mut self) -> Option<Option<String>> {
        match self.take(1)? {
            [0] => Some(None),
            _ => self.string().map(Some),
        }
    }
}

pub(super) fn request(member: usize, data: &[u8]) -> Option<Request> {
    let mut input = Input(data);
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

#[derive(Default)]
struct Output(Vec<u8>);
impl Output {
    fn u32(&mut self, n: u32) -> &mut Self {
        self.0.extend(n.to_le_bytes());
        self
    }
    fn i64(&mut self, n: u64) -> &mut Self {
        self.0.extend(n.to_le_bytes());
        self
    }
    fn string(&mut self, s: &str) -> &mut Self {
        self.u32(s.len() as u32);
        self.0.extend(s.as_bytes());
        self
    }
    fn option<T>(&mut self, v: &Option<T>, put: impl FnOnce(&mut Self, &T)) -> &mut Self {
        self.0.push(v.is_some().into());
        if let Some(v) = v {
            put(self, v)
        }
        self
    }
    /// 记录和分支前面有长度。
    fn record(&mut self, put: impl FnOnce(&mut Self)) {
        let at = self.0.len();
        self.u32(0);
        put(self);
        let n = (self.0.len() - at - 4) as u32;
        self.0[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }
    fn list<T>(&mut self, all: &[T], put: impl Fn(&mut Self, &T)) -> &mut Self {
        self.u32(all.len() as u32);
        for v in all {
            self.record(|o| put(o, v))
        }
        self
    }
    fn problems(&mut self, all: &[Problem]) -> &mut Self {
        self.list(all, |o, p| {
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
            out.problems(problems);
        }
        Answer::Test {
            problems,
            passed,
            failures,
        } => out.record(|o| {
            o.problems(problems).i64(*passed).list(failures, |o, f| {
                o.string(&f.name)
                    .string(&f.file)
                    .u32(f.line)
                    .string(&f.text);
            });
        }),
        Answer::Build { problems, images } => out.record(|o| {
            o.problems(problems).list(images, |o, (name, path)| {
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
