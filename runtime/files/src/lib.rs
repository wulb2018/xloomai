//! 只在一个放行的文件夹里读写（spec/fs.md 第 2、3 节）。都是阻塞的。
//!
//! 每次从放行的文件夹开始，一段一段地往里开，每一段都相对于上一段的句柄，遇到链接就停。
//! 所以检查以后路径被别人换成链接，也不会跑到外面去。
mod detail;
pub mod objects;
mod reader;
#[cfg_attr(windows, path = "windows/mod.rs")]
#[cfg_attr(unix, path = "unix/mod.rs")]
mod system;
pub use detail::{Cause, Detail, Domain, RawCode, Reason, Report, Retry, Source, Unit};
use detail::{Checked, Failure};
pub use reader::{ReadChunk, Reader};

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use system::Dir;

/// 整个读、写和接在末尾，一次最多多少。
pub const MAX_WHOLE: u64 = 16 << 20;
/// `read` 一次最多多少。
pub const MAX_PART: u64 = 4 << 20;
/// 一个文件夹最多列出多少项。
pub const MAX_ENTRIES: usize = 10_000;

/// 用户放行的一个文件夹。
#[derive(Clone, Debug)]
pub struct Folder {
    root: PathBuf,
    can_write: bool,
}

pub enum Request {
    List(String),
    About(String),
    ReadText(String),
    Read { path: String, start: u64, len: u64 },
    Write { path: String, data: Vec<u8> },
    Append { path: String, data: Vec<u8> },
    MakeFolder(String),
    Rename { path: String, to: String },
    Remove(String),
}

impl Request {
    /// 会不会改动文件。这样的请求开始以后要等它做完。
    pub fn changes(&self) -> bool {
        use Request::*;
        !matches!(self, List(_) | About(_) | ReadText(_) | Read { .. })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    List(Vec<Entry>),
    About(Entry),
    Text(String),
    Bytes(Vec<u8>),
    Done,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub path: String,
    pub is_folder: bool,
    pub size: u64,
    /// 从 1970 年起的纳秒数。
    pub modified: i64,
}

/// 顺序和 `std.fs.FsErr` 的分支相同。
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    BadPath(String),
    Missing(String),
    Exists(String),
    WrongKind(String),
    NotText(String),
    TooLarge(String),
    Denied(String),
    Busy(String),
    Failed(String),
}

/// 兼容分支和原始来源分开。改变显示方式不覆盖最初的失败信息。
struct Fault {
    kind: Legacy,
    cause: Cause,
}
enum Legacy {
    BadName,
    Missing,
    Exists,
    WrongKind,
    Denied,
    Busy,
    Io(io::Error),
    Failed(String),
}
type Res<T> = Result<T, Fault>;

impl Legacy {
    fn reason(&self) -> Reason {
        match self {
            Self::BadName => Reason::InvalidPath,
            Self::Missing => Reason::Missing,
            Self::Exists => Reason::AlreadyExists,
            Self::WrongKind => Reason::WrongKind,
            Self::Denied => Reason::PermissionDenied,
            Self::Busy => Reason::Busy,
            Self::Io(e) => Reason::Io(e.kind()),
            Self::Failed(_) => Reason::Other,
        }
    }
}

impl From<io::Error> for Fault {
    fn from(e: io::Error) -> Self {
        let code = e.raw_os_error();
        let kind = system::fault(&e).unwrap_or(Legacy::Io(e));
        let reason = kind.reason();
        let cause = match code {
            Some(code) => Cause::system(reason, system::DOMAIN, code as u32),
            None => Cause::local(Source::Library, reason),
        };
        Self { kind, cause }
    }
}
impl Fault {
    fn library(kind: Legacy) -> Self {
        Self {
            cause: Cause::local(Source::Library, kind.reason()),
            kind,
        }
    }
    fn refused() -> Self {
        Self {
            kind: Legacy::Denied,
            cause: Cause::local(Source::Policy, Reason::Forbidden),
        }
    }
    fn moved(kind: Legacy) -> Self {
        Self {
            kind,
            cause: Cause::local(Source::Policy, Reason::RootChanged),
        }
    }
    fn remap(self, kind: Legacy) -> Self {
        Self {
            kind,
            cause: self.cause,
        }
    }

    fn at(self, path: &str) -> Failure {
        let path = path.to_owned();
        let legacy = match self.kind {
            Legacy::BadName => Error::BadPath(path),
            Legacy::Missing => Error::Missing(path),
            Legacy::Exists => Error::Exists(path),
            Legacy::WrongKind => Error::WrongKind(path),
            Legacy::Denied => Error::Denied(path),
            Legacy::Busy => Error::Busy(path),
            Legacy::Io(e) if e.kind() == io::ErrorKind::StorageFull => {
                Error::Failed(format!("{path}: the disk is full"))
            }
            Legacy::Io(e) => Error::Failed(format!("{path}: {e}")),
            Legacy::Failed(why) => Error::Failed(why),
        };
        Failure(legacy, self.cause)
    }
}

struct Info {
    is_folder: bool,
    size: u64,
    modified: i64,
}
impl Info {
    fn entry(self, path: &str) -> Entry {
        Entry {
            path: path.into(),
            is_folder: self.is_folder,
            size: if self.is_folder { 0 } else { self.size },
            modified: self.modified,
        }
    }
}

/// 核对过写法的路径。
struct At<'a> {
    text: &'a str,
    parts: Vec<&'a str>,
}
impl<'a> At<'a> {
    fn parse(text: &'a str) -> Checked<Self> {
        let parts: Vec<_> = text.split('/').collect();
        if !parts.iter().all(|s| spelled(s)) {
            return Err(Failure::library(
                Error::BadPath(text.into()),
                Reason::InvalidPath,
            ));
        }
        if parts.iter().any(|s| hidden(s)) {
            return Err(Failure::policy(
                Error::Denied(text.into()),
                Reason::Forbidden,
            ));
        }
        Ok(Self { text, parts })
    }
    /// 同上，空的是放行的文件夹自己。
    fn whole(text: &'a str) -> Checked<Self> {
        if text.is_empty() {
            return Ok(Self {
                text,
                parts: vec![],
            });
        }
        Self::parse(text)
    }
    fn fail(&self) -> impl Fn(Fault) -> Failure + '_ {
        |e| e.at(self.text)
    }
    fn limit(&self, size: u64, most: u64) -> Checked<()> {
        if size > most {
            return Err(Failure::policy(
                Error::TooLarge(self.text.into()),
                Reason::TooLarge,
            ));
        }
        Ok(())
    }
}

/// 两个系统上都能用、含义相同的名字。设备名在 Windows 上打开的不是文件。
fn spelled(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let port = stem.strip_prefix("COM").or(stem.strip_prefix("LPT"));
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || port
        .is_some_and(|n| matches!(n, "¹" | "²" | "³") || matches!(n.as_bytes(), [b'1'..=b'9']));
    let strange = |c: char| c.is_control() || c == '\\' || c == ':';
    !s.is_empty() && !s.ends_with(['.', ' ']) && !device && !s.contains(strange)
}

/// 放行了也不给的：名字以点开头的，和系统在磁盘根上放的。
fn hidden(s: &str) -> bool {
    let system = ["$RECYCLE.BIN", "System Volume Information"];
    s.starts_with('.') || cfg!(windows) && system.iter().any(|n| n.eq_ignore_ascii_case(s))
}

/// 杀毒软件和索引服务会短暂占用刚改过的文件，隔一会儿再试。
fn retry<T>(mut act: impl FnMut() -> Res<T>) -> Res<T> {
    let times = if cfg!(windows) { 20 } else { 0 };
    for _ in 0..times {
        match act() {
            Err(e) if matches!(e.kind, Legacy::Busy) => {
                std::thread::sleep(Duration::from_millis(20))
            }
            done => return done,
        }
    }
    act()
}

/// `path` 在 `base` 里面或者就是它。
fn within(path: &[&str], base: &[&str]) -> bool {
    path.len() >= base.len() && path.iter().zip(base).all(|(a, b)| system::same(a, b))
}

impl Folder {
    /// 文件夹自己可以是链接，换成真正的位置。
    pub fn open(dir: &Path, can_write: bool) -> Result<Self, String> {
        let shown = dir.display();
        let root = dir.canonicalize();
        let root = root.map_err(|e| format!("cannot open folder {shown}: {e}"))?;
        if !root.is_dir() {
            return Err(format!("{shown} is not a folder"));
        }
        if root.to_str().is_none() {
            return Err(format!(
                "the name of {shown} has characters that cannot be shown"
            ));
        }
        let folder = Self { root, can_write };
        match folder.perform(Request::List(String::new()), &[]) {
            Err(Error::Denied(_)) => {
                Err(format!("the system does not allow reading folder {shown}"))
            }
            Err(Error::Failed(e)) => Err(e),
            _ => Ok(folder),
        }
    }
    pub fn can_write(&self) -> bool {
        self.can_write
    }
    /// 真正的位置，用这个系统的写法。
    pub fn place(&self) -> String {
        system::shown(&self.root)
    }
    /// 真正的位置，已经解析过链接。
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 完整路径 `place` 是不是它自己或者里面的一个文件夹，是的话返回真正的位置。
    pub fn holds(&self, place: &str) -> Option<PathBuf> {
        let real = Path::new(place).canonicalize().ok()?;
        let inside = real.starts_with(&self.root) && real.is_dir();
        inside.then(|| system::shown(&real).into())
    }

    /// `own` 是宿主自己的文件夹和文件，在放行的文件夹里也不给，要写已经解析过链接的位置。
    pub fn perform(&self, request: Request, own: &[PathBuf]) -> Result<Answer, Error> {
        self.perform_detailed(request, own).result
    }

    fn work<'a>(&'a self, own: &'a [PathBuf], detail: Detail) -> Work<'a> {
        let own: Vec<Vec<&str>> = own
            .iter()
            .filter_map(|p| p.strip_prefix(&self.root).ok()?.to_str())
            .map(|p| p.split(std::path::is_separator).collect())
            .collect();
        Work {
            folder: self,
            own,
            detail,
        }
    }

    /// 同一次执行同时给出兼容回答与结构化信息。对外只传递经过筛选的 detail。
    pub fn perform_detailed(&self, request: Request, own: &[PathBuf]) -> Report {
        let mut work = self.work(own, Detail::new(&request));
        let result = match request {
            Request::List(path) => work.list(&path).map(Answer::List),
            Request::About(path) => work.about(&path).map(Answer::About),
            Request::ReadText(path) => work.read_text(&path).map(Answer::Text),
            Request::Read { path, start, len } => work.read(&path, start, len).map(Answer::Bytes),
            Request::Write { path, data } => work.write(&path, &data),
            Request::Append { path, data } => work.append(&path, &data),
            Request::MakeFolder(path) => work.make_folder(&path),
            Request::Rename { path, to } => work.rename(&path, &to),
            Request::Remove(path) => work.remove(&path),
        };
        work.detail.finish(result)
    }
}

struct Work<'a> {
    folder: &'a Folder,
    detail: Detail,
    /// 宿主自己的，相对于放行的文件夹。
    own: Vec<Vec<&'a str>>,
}

impl Work<'_> {
    /// 碰不碰得到宿主自己的东西。`whole` 是连里面的一起动。
    fn guard(&self, at: &At, whole: bool) -> Checked<()> {
        let parts = &at.parts;
        let hit = |own: &Vec<&str>| within(parts, own) || whole && within(own, parts);
        if self.own.iter().any(hit) {
            return Err(Failure::policy(
                Error::Denied(at.text.into()),
                Reason::Protected,
            ));
        }
        Ok(())
    }
    fn change(&self, at: &At, whole: bool) -> Checked<()> {
        if !self.folder.can_write {
            return Err(Failure::policy(
                Error::Denied(at.text.into()),
                Reason::ReadOnly,
            ));
        }
        self.guard(at, whole)
    }

    /// 一段一段地走进去。`make` 时没有的就新建。
    fn enter(&self, parts: &[&str], make: bool) -> Res<Dir> {
        let mut dir = Dir::root(&self.folder.root)?;
        for name in parts {
            let next = retry(|| {
                if make {
                    dir.make(name)
                } else {
                    dir.enter(name)
                }
            });
            let next = next?;
            dir.known(name)?;
            dir = next;
        }
        Ok(dir)
    }
    /// 走到它所在的文件夹。
    fn beside<'p>(&self, at: &At<'p>, make: bool) -> Res<(Dir, &'p str)> {
        let (name, above) = at
            .parts
            .split_last()
            .expect("an empty path cannot get here");
        let dir = self.enter(above, make).map_err(|e| {
            // 兼容接口把上层非目录报告为缺失。详细信息保留原原因。
            if !make && matches!(e.kind, Legacy::WrongKind) {
                e.remap(Legacy::Missing)
            } else {
                e
            }
        })?;
        if name.contains('~') && dir.info(name).is_ok() {
            dir.known(name)?;
        }
        Ok((dir, name))
    }

    fn list(&self, path: &str) -> Checked<Vec<Entry>> {
        let at = At::whole(path)?;
        self.guard(&at, false)?;
        let mut found = vec![];
        let dir = self.enter(&at.parts, false).map_err(at.fail())?;
        let done = dir.list(|name, info| {
            if !spelled(name) || hidden(name) {
                return true;
            }
            let mut parts = at.parts.clone();
            parts.push(name);
            if self.own.iter().any(|own| within(&parts, own)) {
                return true;
            }
            found.push(info.entry(&parts.join("/")));
            found.len() <= MAX_ENTRIES
        });
        done.map_err(at.fail())?;
        at.limit(found.len() as u64, MAX_ENTRIES as u64)?;
        found.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(found)
    }

    fn about(&self, path: &str) -> Checked<Entry> {
        let at = At::whole(path)?;
        self.guard(&at, false)?;
        let info = if at.parts.is_empty() {
            self.enter(&[], false).and_then(|dir| dir.itself())
        } else {
            self.beside(&at, false).and_then(|(dir, n)| dir.info(n))
        };
        info.map(|i| i.entry(path)).map_err(at.fail())
    }

    fn open(&self, at: &At) -> Checked<File> {
        self.guard(at, false)?;
        let file = self.beside(at, false);
        file.and_then(|(dir, name)| retry(|| dir.read(name)))
            .map_err(at.fail())
    }
    fn take(&mut self, at: &At, file: &mut File, most: u64) -> Checked<Vec<u8>> {
        let mut data = vec![];
        let done = file.take(most).read_to_end(&mut data);
        self.detail.completed = Some(data.len() as u64);
        done.map_err(|e| Fault::from(e).at(at.text))?;
        self.detail.eof_observed = (data.len() as u64) < most;
        Ok(data)
    }
    fn read_text(&mut self, path: &str) -> Checked<String> {
        let at = At::parse(path)?;
        let mut file = self.open(&at)?;
        let data = self.take(&at, &mut file, MAX_WHOLE + 1)?;
        at.limit(data.len() as u64, MAX_WHOLE)?;
        let text = String::from_utf8(data)
            .map_err(|_| Failure::library(Error::NotText(path.into()), Reason::NotText))?;
        match text.strip_prefix('\u{feff}') {
            Some(rest) => Ok(rest.into()),
            None => Ok(text),
        }
    }
    fn read(&mut self, path: &str, start: u64, len: u64) -> Checked<Vec<u8>> {
        let at = At::parse(path)?;
        at.limit(len, MAX_PART)?;
        let mut file = self.open(&at)?;
        let there = file.seek(SeekFrom::Start(start));
        there.map_err(|e| Fault::from(e).at(path))?;
        self.take(&at, &mut file, len)
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Checked<Answer> {
        let at = At::parse(path)?;
        self.change(&at, false)?;
        at.limit(data.len() as u64, MAX_WHOLE)?;
        self.detail.changing();
        let (dir, name) = self.beside(&at, true).map_err(at.fail())?;
        dir.write(name, data).map_err(at.fail())?;
        Ok(Answer::Done)
    }
    fn append(&mut self, path: &str, data: &[u8]) -> Checked<Answer> {
        let at = At::parse(path)?;
        self.change(&at, false)?;
        at.limit(data.len() as u64, MAX_WHOLE)?;
        self.detail.changing();
        let (dir, name) = self.beside(&at, true).map_err(at.fail())?;
        let mut file = retry(|| dir.append(name)).map_err(at.fail())?;
        // write_all 不返回出错前已确认的前缀。不能用文件长度差推算，
        // 其他进程也可能在追加。只重试未写入的 Interrupted。
        let mut written = 0;
        while written < data.len() {
            let error = match file.write(&data[written..]) {
                Ok(0) => io::Error::from(io::ErrorKind::WriteZero),
                Ok(n) => {
                    written += n;
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => e,
            };
            if written != 0 {
                self.detail.completed = Some(written as u64);
                self.detail.retry = Retry::No;
            }
            return Err(Fault::from(error).at(path));
        }
        Ok(Answer::Done)
    }
    fn make_folder(&mut self, path: &str) -> Checked<Answer> {
        let at = At::whole(path)?;
        self.change(&at, false)?;
        self.detail.changing();
        self.enter(&at.parts, true).map_err(at.fail())?;
        Ok(Answer::Done)
    }
    fn rename(&mut self, path: &str, to: &str) -> Checked<Answer> {
        let (from, to) = (At::parse(path)?, At::parse(to)?);
        self.change(&from, true)?;
        self.change(&to, false)?;
        // 不能放进自己里面。
        if to.parts.len() > from.parts.len() && within(&to.parts, &from.parts) {
            return Err(Failure::library(
                Error::BadPath(to.text.into()),
                Reason::InvalidPath,
            ));
        }
        let (dir, name) = self.beside(&from, false).map_err(from.fail())?;
        dir.info(name).map_err(from.fail())?;
        if from.parts == to.parts {
            return Ok(Answer::Done);
        }
        self.detail.changing();
        let (into, new) = self.beside(&to, true).map_err(to.fail())?;
        match retry(|| dir.rename(name, &into, new)) {
            Err(e) if matches!(e.kind, Legacy::Exists | Legacy::BadName) => Err(e.at(to.text)),
            Err(e) => Err(e.at(path)),
            Ok(()) => Ok(Answer::Done),
        }
    }
    fn remove(&mut self, path: &str) -> Checked<Answer> {
        let at = At::parse(path)?;
        self.change(&at, true)?;
        let (dir, name) = self.beside(&at, false).map_err(at.fail())?;
        dir.info(name).map_err(at.fail())?;
        self.detail.changing();
        dir.trash(name).map_err(at.fail())?;
        Ok(Answer::Done)
    }
}

impl Dir {
    /// Windows 上 `.git` 还有一个短名字 `GIT~1`。用列出来的名字才行，免得绕过上面的检查。
    fn known(&self, name: &str) -> Res<()> {
        if !name.contains('~') {
            return Ok(());
        }
        let mut found = false;
        self.list(|n, _| {
            found = system::same(n, name);
            !found
        })?;
        found.then_some(()).ok_or_else(Fault::refused)
    }
}
