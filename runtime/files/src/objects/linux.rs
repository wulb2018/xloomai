use super::*;
use std::{
    ffi::CString,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{
            ffi::{OsStrExt, OsStringExt},
            fs::MetadataExt,
        },
    },
};
fn name(s: &OsStr) -> Result<CString> {
    CString::new(s.as_bytes()).map_err(|_| invalid())
}
fn check(n: i32) -> Result<i32> {
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(n)
    }
}
fn flags(access: Access) -> i32 {
    match access {
        Access::Update => libc::O_RDWR,
        Access::Read => libc::O_RDONLY,
        Access::Append => libc::O_WRONLY | libc::O_APPEND,
    }
}
fn at(dir: i32, s: &OsStr, flags: i32) -> Result<File> {
    let n = name(s)?;
    // SAFETY: single checked component and live parent fd or trusted host path.
    let fd = check(unsafe {
        libc::openat(
            dir,
            n.as_ptr(),
            flags | libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600,
        )
    })?;
    Ok(unsafe { File::from_raw_fd(fd) })
}
pub(super) fn root(path: &Path, single: Option<Access>) -> Result<File> {
    if !path.is_absolute() {
        return Err(invalid());
    }
    if let Some(access) = single {
        let pinned = at(libc::AT_FDCWD, path.as_os_str(), libc::O_PATH)?;
        if !pinned.metadata()?.is_file() {
            return Err(deny());
        }
        return duplicate(&pinned, access);
    }
    at(
        libc::AT_FDCWD,
        path.as_os_str(),
        libc::O_DIRECTORY | libc::O_RDONLY,
    )
}
pub(super) fn duplicate(file: &File, access: Access) -> Result<File> {
    let copy = File::options()
        .read(access != Access::Append)
        .write(access == Access::Update)
        .append(access == Access::Append)
        .open(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    if identity(file)? != identity(&copy)? {
        return Err(deny());
    }
    Ok(copy)
}
pub(super) fn enter(dir: &File, s: &OsStr) -> Result<File> {
    at(dir.as_raw_fd(), s, libc::O_DIRECTORY | libc::O_RDONLY)
}
pub(super) fn node(dir: &File, s: &OsStr) -> Result<File> {
    at(dir.as_raw_fd(), s, libc::O_PATH)
}
pub(super) fn identity(file: &File) -> Result<(u64, Vec<u8>)> {
    let meta = file.metadata()?;
    Ok((meta.dev(), meta.ino().to_le_bytes().to_vec()))
}
pub(super) fn open(
    dir: &File,
    s: &OsStr,
    access: Access,
    creation: Creation,
    sparse: bool,
    _temporary: bool,
) -> Result<File> {
    if sparse {
        let mut stat = std::mem::MaybeUninit::uninit();
        // SAFETY: successful fstatfs initializes the buffer.
        check(unsafe { libc::fstatfs(dir.as_raw_fd(), stat.as_mut_ptr()) })?;
        if !matches!(
            unsafe { stat.assume_init() }.f_type,
            0xef53 | 0x01021994 | 0x58465342 | 0x9123683e
        ) {
            return Err(unsupported());
        }
    }
    let new = || {
        at(
            dir.as_raw_fd(),
            s,
            flags(access) | libc::O_CREAT | libc::O_EXCL,
        )
    };
    if creation == Creation::Exclusive {
        return new();
    }
    if creation == Creation::OpenOrCreate {
        match new() {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            result => return result,
        }
    }
    // An O_PATH check prevents opening a FIFO or device, even on replacement.
    let pinned = node(dir, s)?;
    if !pinned.metadata()?.is_file() {
        return Err(deny());
    }
    let file = duplicate(&pinned, access)?;
    if creation == Creation::Truncate {
        file.set_len(0)?
    }
    Ok(file)
}
pub(super) fn entries(dir: &File) -> Result<Names> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()))? {
        let n = entry?.file_name();
        if super::check(&n).is_ok() {
            names.push(n)
        }
        if names.len() > 16384 {
            return Err(invalid());
        }
    }
    Ok(names)
}
pub(super) fn make(dir: &File, s: &OsStr) -> Result<()> {
    let s = name(s)?;
    check(unsafe { libc::mkdirat(dir.as_raw_fd(), s.as_ptr(), 0o700) })?;
    Ok(())
}
pub(super) fn read_link(dir: &File, s: &OsStr) -> Result<OsString> {
    let s = name(s)?;
    let mut bytes = vec![0u8; 65536];
    let n = unsafe {
        libc::readlinkat(
            dir.as_raw_fd(),
            s.as_ptr(),
            bytes.as_mut_ptr().cast(),
            bytes.len(),
        )
    };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    if n as usize >= bytes.len() {
        return Err(invalid());
    }
    bytes.truncate(n as usize);
    Ok(OsString::from_vec(bytes))
}
pub(super) fn link(dir: &File, s: &OsStr, to: &File, dest: &OsStr) -> Result<()> {
    let (s, t) = (name(s)?, name(dest)?);
    check(unsafe { libc::linkat(dir.as_raw_fd(), s.as_ptr(), to.as_raw_fd(), t.as_ptr(), 0) })?;
    Ok(())
}
pub(super) fn symbolic(target: &Path, to: &File, dest: &OsStr, _directory: bool) -> Result<()> {
    let (s, t) = (name(target.as_os_str())?, name(dest)?);
    check(unsafe { libc::symlinkat(s.as_ptr(), to.as_raw_fd(), t.as_ptr()) })?;
    Ok(())
}
pub(super) fn move_to(
    from: &File,
    s: &OsStr,
    file: &File,
    to: &File,
    dest: &OsStr,
    replace: bool,
) -> Result<()> {
    if identity(file)? != identity(&node(from, s)?)? {
        return Err(deny());
    }
    let (s, t) = (name(s)?, name(dest)?);
    check(unsafe {
        libc::renameat2(
            from.as_raw_fd(),
            s.as_ptr(),
            to.as_raw_fd(),
            t.as_ptr(),
            if replace { 0 } else { libc::RENAME_NOREPLACE },
        )
    })?;
    Ok(())
}
pub(super) fn remove(dir: &File, s: &OsStr, file: &File) -> Result<()> {
    if identity(file)? != identity(&node(dir, s)?)? {
        return Err(deny());
    }
    let flag = if file.metadata()?.is_dir() {
        libc::AT_REMOVEDIR
    } else {
        0
    };
    let s = name(s)?;
    check(unsafe { libc::unlinkat(dir.as_raw_fd(), s.as_ptr(), flag) })?;
    Ok(())
}
pub(super) fn permissions(f: &File) -> Result<Vec<u8>> {
    Ok((f.metadata()?.mode() & 0o777).to_le_bytes().to_vec())
}
pub(super) fn set_permissions(f: &File, data: &[u8]) -> Result<()> {
    let bits = u32::from_le_bytes(data.try_into().map_err(|_| invalid())?);
    if bits > 0o777 {
        return Err(invalid());
    }
    let m = f.metadata()?;
    if !m.is_dir() && !m.is_file() {
        return Err(deny());
    }
    let path = name(OsStr::new(&format!("/proc/self/fd/{}", f.as_raw_fd())))?;
    check(unsafe { libc::chmod(path.as_ptr(), bits) })?;
    Ok(())
}

pub(super) fn secure(dir: &File, s: &OsStr, _write: bool) -> Result<File> {
    node(dir, s)
}
use super::watch::Batch;
pub(super) struct Events(File);
impl Events {
    pub(super) fn new(dir: &File) -> Result<Self> {
        let path = name(OsStr::new(&format!("/proc/self/fd/{}", dir.as_raw_fd())))?;
        // SAFETY: each observer owns its own non-blocking fd, closed on drop.
        let fd = check(unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) })?;
        let file = unsafe { File::from_raw_fd(fd) };
        let mask = libc::IN_ATTRIB
            | libc::IN_MODIFY
            | libc::IN_CREATE
            | libc::IN_DELETE
            | libc::IN_MOVE
            | libc::IN_DELETE_SELF
            | libc::IN_MOVE_SELF
            | libc::IN_ONLYDIR;
        check(unsafe { libc::inotify_add_watch(fd, path.as_ptr(), mask) })?;
        Ok(Self(file))
    }
    pub(super) fn poll(&mut self) -> Result<Batch> {
        let mut buf = [0u8; 16384];
        let n = match self.0.read(&mut buf) {
            Ok(0) => return Ok(Batch::Invalid),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(Batch::Empty),
            Err(e) => return Err(e),
        };
        let mut pos = 0;
        let mut count = 0;
        let mut lost = false;
        while pos < n {
            if n - pos < 16 {
                return Ok(Batch::Lost);
            }
            let mask = u32::from_ne_bytes(buf[pos + 4..pos + 8].try_into().unwrap());
            let len = u32::from_ne_bytes(buf[pos + 12..pos + 16].try_into().unwrap()) as usize;
            if len > n - pos - 16 {
                return Ok(Batch::Lost);
            }
            if mask
                & (libc::IN_IGNORED | libc::IN_UNMOUNT | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF)
                != 0
            {
                return Ok(Batch::Invalid);
            }
            lost |= mask & libc::IN_Q_OVERFLOW != 0;
            count += 1;
            pos += 16 + len;
        }
        Ok(if lost {
            Batch::Lost
        } else {
            Batch::Count(count)
        })
    }
}
