//! `std.fs.Folder@1`：成员的参数和结果，换成 `x_files` 的请求和回答。
use super::*;
use x_files::{Answer, Entry, Error, Request};

enum Asked {
    Place,
    CanWrite,
    Files(Request),
}

/// 外层没有值是参数读不出来，里层的错误是线写错了。
fn request(member: usize, data: &[u8]) -> Option<Result<Asked, String>> {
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

fn answer(answer: &Result<Answer, Error>) -> Vec<u8> {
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

/// 只读出第一个参数。
fn path(input: &Slot, mem: Vec<u8>) -> String {
    let path = Kind::Folder.abi().1.encode(&input.first(), mem);
    let path = path.ok().and_then(|p| Input::new(&p).string());
    path.unwrap_or_default()
}

/// 解析过链接的位置。文件可以还不存在。
fn real(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok().or_else(|| {
        let dir = match path.parent()? {
            d if d.as_os_str().is_empty() => Path::new("."),
            d => d,
        };
        Some(dir.canonicalize().ok()?.join(path.file_name()?))
    })
}

impl Call<'_> {
    pub(super) async fn files(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Folder(folder) = &site.what else {
            return Err("std.fs 的提供方不对".into());
        };
        let Ok(data) = Kind::Folder.abi().1.encode(input, mem.clone()) else {
            let path = path(input, mem);
            return Ok(Reply::Done(answer(&Err(Error::TooLarge(path)))));
        };
        let asked = request(member, &data).ok_or("std.fs 的参数无效")?;
        drop(data);
        let request = match asked {
            Ok(Asked::Place) => return Ok(Reply::text(&folder.place())),
            Ok(Asked::CanWrite) => return Ok(Reply::Done(vec![folder.can_write().into()])),
            Ok(Asked::Files(request)) => request,
            Err(why) => return Ok(Reply::Broken(why)),
        };
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let own = self.vm.st().own_places();
        let changes = request.changes();
        let stop = turn.stop.clone();
        let folder = folder.clone();
        let mut work = net::io().spawn_blocking(move || {
            let _turn = turn;
            let own: Vec<_> = own.iter().filter_map(|p| real(p)).collect();
            folder.perform(request, &own)
        });
        let done = match stop.until(&mut work).await {
            Some(done) => done,
            // 已经开始写就写完，照实返回，这样写好的能撤销。
            None if changes => work.await,
            None => return Ok(Reply::Cancelled),
        };
        let done = done.unwrap_or_else(|e| Err(Error::Failed(format!("宿主出错：{e}"))));
        Ok(Reply::Done(answer(&done)))
    }
}
