//! 每一段都用 `openat` 相对于上一段打开，`O_NOFOLLOW` 让链接打不开。
use super::{Domain, Fault, Info, Legacy, Res};
use libc::{c_char, c_int, mode_t, AT_FDCWD, AT_SYMLINK_NOFOLLOW};
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
mod trash;

pub(super) const DOMAIN: Domain = Domain::Errno;

const FOLDER: c_int = libc::O_PATH | libc::O_DIRECTORY;
/// 管道没有人写时，打开它会一直等。
const FILE: c_int = libc::O_NONBLOCK | libc::O_NOCTTY;

/// 磁盘可能不分大小写，宁可多拦。
pub fn same(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}
pub fn shown(path: &Path) -> String {
    path.display().to_string()
}

pub fn fault(e: &io::Error) -> Option<Legacy> {
    Some(match e.raw_os_error()? {
        libc::ENOENT => Legacy::Missing,
        libc::EEXIST => Legacy::Exists,
        libc::EACCES | libc::EPERM | libc::EROFS | libc::ELOOP => Legacy::Denied,
        libc::ENOTDIR | libc::EISDIR => Legacy::WrongKind,
        libc::ENAMETOOLONG | libc::EILSEQ => Legacy::BadName,
        libc::EBUSY | libc::ETXTBSY => Legacy::Busy,
        _ => return None,
    })
}

fn text(s: &[u8]) -> Res<CString> {
    CString::new(s).map_err(|_| Fault::library(Legacy::BadName))
}
fn check(n: c_int) -> io::Result<c_int> {
    match n {
        -1 => Err(io::Error::last_os_error()),
        n => Ok(n),
    }
}
/// 链接、设备和管道没有。
fn describe(s: &libc::stat) -> Option<Info> {
    let seconds = s.st_mtime.saturating_mul(1_000_000_000);
    Some(Info {
        is_folder: match s.st_mode & libc::S_IFMT {
            libc::S_IFREG => false,
            libc::S_IFDIR => true,
            _ => return None,
        },
        size: s.st_size as u64,
        modified: seconds.saturating_add(s.st_mtime_nsec),
    })
}

/// 一个打开着的文件夹。
pub struct Dir(OwnedFd);

impl Dir {
    pub(crate) fn pinned(f: File) -> Self {
        Self(f.into())
    }
    pub fn root(path: &Path) -> Res<Self> {
        let gone = |why: String| Legacy::Failed(format!("granted folder {} {why}", shown(path)));
        let name = text(path.as_os_str().as_bytes())?;
        let dir = open(AT_FDCWD, &name, FOLDER, 0);
        let dir = Self(dir.map_err(|e| {
            let kind = gone(format!("cannot be opened: {e}"));
            Fault::from(e).remap(kind)
        })?);
        // 放行以后它上面的某一段可能被换成了链接。
        match dir.path() {
            Ok(real) if real == path => Ok(dir),
            Ok(_) => Err(Fault::moved(gone("has moved".into()))),
            Err(e) => Err(Fault::from(e).remap(gone("has moved".into()))),
        }
    }
    fn path(&self) -> io::Result<PathBuf> {
        std::fs::read_link(format!("/proc/self/fd/{}", self.0.as_raw_fd()))
    }
    fn open(&self, name: &str, flags: c_int, mode: mode_t) -> Res<OwnedFd> {
        let flags = flags | libc::O_NOFOLLOW;
        Ok(open(
            self.0.as_raw_fd(),
            &text(name.as_bytes())?,
            flags,
            mode,
        )?)
    }
    fn stat(&self, name: &CStr) -> io::Result<libc::stat> {
        let mut s = unsafe { std::mem::zeroed() };
        let at = self.0.as_raw_fd();
        check(unsafe { libc::fstatat(at, name.as_ptr(), &mut s, AT_SYMLINK_NOFOLLOW) })?;
        Ok(s)
    }

    pub fn enter(&self, name: &str) -> Res<Self> {
        let next = self.open(name, FOLDER, 0).map(Self);
        // 链接和文件都是“不是文件夹”，分开说。
        match next {
            Err(e) if matches!(e.kind, Legacy::WrongKind) => self.info(name).and(Err(e)),
            next => next,
        }
    }
    pub fn make(&self, name: &str) -> Res<Self> {
        let made = text(name.as_bytes())?;
        let made = check(unsafe { libc::mkdirat(self.0.as_raw_fd(), made.as_ptr(), 0o777) });
        match made {
            Err(e) if e.raw_os_error() != Some(libc::EEXIST) => Err(e.into()),
            _ => self.enter(name),
        }
    }

    pub fn itself(&self) -> Res<Info> {
        let mut s = unsafe { std::mem::zeroed() };
        check(unsafe { libc::fstat(self.0.as_raw_fd(), &mut s) })?;
        describe(&s).ok_or_else(Fault::refused)
    }
    /// 链接、设备和管道是 `Denied`。
    pub fn info(&self, name: &str) -> Res<Info> {
        describe(&self.stat(&text(name.as_bytes())?)?).ok_or_else(Fault::refused)
    }

    /// 每一项调用一次 `each`，它返回 `false` 时不再往下看。链接不算。
    pub fn list(&self, mut each: impl FnMut(&str, Info) -> bool) -> Res<()> {
        struct Reading(*mut libc::DIR);
        impl Drop for Reading {
            fn drop(&mut self) {
                unsafe { libc::closedir(self.0) };
            }
        }
        let own = self.open(".", libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
        let dir = unsafe { libc::fdopendir(own.as_raw_fd()) };
        if dir.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        // 由 `closedir` 来关。
        std::mem::forget(own);
        let dir = Reading(dir);
        loop {
            unsafe { *libc::__errno_location() = 0 };
            let item = unsafe { libc::readdir(dir.0) };
            if item.is_null() {
                let e = io::Error::last_os_error();
                return match e.raw_os_error() {
                    Some(0) => Ok(()),
                    _ => Err(e.into()),
                };
            }
            let name = unsafe { CStr::from_ptr((*item).d_name.as_ptr()) };
            let Ok(shown) = name.to_str() else { continue };
            // 列出以后被别人删了的不算。
            let info = self.stat(name).ok().and_then(|s| describe(&s));
            if info.is_some_and(|info| !each(shown, info)) {
                return Ok(());
            }
        }
    }

    fn file(&self, name: &str, flags: c_int) -> Res<File> {
        // 先看一眼，打开设备可能有副作用。
        match self.info(name) {
            Ok(i) if i.is_folder => return Err(Fault::library(Legacy::WrongKind)),
            Err(e) if matches!(e.kind, Legacy::Missing) && flags & libc::O_CREAT != 0 => {}
            Err(e) => return Err(e),
            Ok(_) => {}
        }
        let file = File::from(self.open(name, flags | FILE, 0o666)?);
        match file.metadata()?.is_file() {
            true => Ok(file),
            false => Err(Fault::refused()),
        }
    }
    pub fn read(&self, name: &str) -> Res<File> {
        self.file(name, libc::O_RDONLY)
    }
    pub fn append(&self, name: &str) -> Res<File> {
        self.file(name, libc::O_WRONLY | libc::O_APPEND | libc::O_CREAT)
    }

    /// 写在旁边，刷到磁盘，再换掉原来的。
    pub fn write(&self, name: &str, data: &[u8]) -> Res<()> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // 改名不看原来的文件让不让写，自己先看。
        let old = match self.file(name, libc::O_WRONLY) {
            Ok(old) => Some(old),
            Err(e) if matches!(e.kind, Legacy::Missing) => None,
            Err(e) => return Err(e),
        };
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let beside = format!(".x-{}-{id}.tmp", std::process::id());
        let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL;
        let mut new = File::from(self.open(&beside, flags, 0o666)?);
        let (from, to) = (text(beside.as_bytes())?, text(name.as_bytes())?);
        let here = self.0.as_raw_fd();
        let done = (|| {
            new.write_all(data)?;
            if let Some(old) = old {
                new.set_permissions(old.metadata()?.permissions())?;
            }
            new.sync_all()?;
            check(unsafe { libc::renameat(here, from.as_ptr(), here, to.as_ptr()) })?;
            // 改名也要刷到磁盘。有的文件系统不支持刷文件夹。
            if let Ok(dir) = self.open(".", libc::O_RDONLY | libc::O_DIRECTORY, 0) {
                let _ = File::from(dir).sync_all();
            }
            Ok(())
        })();
        if done.is_err() {
            unsafe { libc::unlinkat(here, from.as_ptr(), 0) };
        }
        done
    }

    pub fn rename(&self, name: &str, into: &Dir, new: &str) -> Res<()> {
        let (from, to) = (text(name.as_bytes())?, text(new.as_bytes())?);
        Ok(move_file(self, &from, into, &to)?)
    }
    pub fn trash(&self, name: &str) -> Res<()> {
        trash::put(self, name)
    }
}

fn open(at: c_int, name: &CStr, flags: c_int, mode: mode_t) -> io::Result<OwnedFd> {
    loop {
        let flags = flags | libc::O_CLOEXEC;
        match check(unsafe { libc::openat(at, name.as_ptr(), flags, mode) }) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
            Ok(fd) => return Ok(unsafe { OwnedFd::from_raw_fd(fd) }),
        }
    }
}

/// 移动，新的位置已经有东西时不做。
fn move_file(from: &Dir, name: &CStr, into: &Dir, new: &CStr) -> io::Result<()> {
    let (a, b) = (from.0.as_raw_fd(), into.0.as_raw_fd());
    let (name, new): (*const c_char, _) = (name.as_ptr(), new);
    let done = unsafe {
        let way = libc::RENAME_NOREPLACE;
        libc::syscall(libc::SYS_renameat2, a, name, b, new.as_ptr(), way)
    };
    match check(done as c_int) {
        // 有的文件系统不支持“不盖掉”，只能先看一眼。
        Err(e) if matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) => {
            match into.stat(new) {
                Ok(_) => Err(io::Error::from_raw_os_error(libc::EEXIST)),
                Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {
                    check(unsafe { libc::renameat(a, name, b, new.as_ptr()) }).map(drop)
                }
                Err(e) => Err(e),
            }
        }
        done => done.map(drop),
    }
}
