//! Linux 程序文件的运行条件：
//! - 程序目录只读、`/tmp` 只读或 noexec 均可，镜像直接装入匿名内存。
//! - 程序本身在 noexec 磁盘上时系统拒绝启动。缺少执行权限时先 chmod +x。
//! - strip 会丢掉末尾的内容。只有执行权限、不能读自己时（如 0711 的非所有者），
//!   也会像普通的 xhost 一样启动。

use std::os::unix::fs::OpenOptionsExt;
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

#[cfg(target_os = "linux")]
pub fn own_image() -> io::Result<File> {
    File::open("/proc/self/exe").or_else(|e| match started_as() {
        Some(path) => File::open(path),
        None => Err(e),
    })
}

// AT_EXECFN 可以是相对路径，要在改变工作目录前使用。
#[cfg(target_os = "linux")]
fn started_as() -> Option<PathBuf> {
    use std::ffi::{c_ulong, CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;

    const AT_SECURE: c_ulong = 23;
    const AT_EXECFN: c_ulong = 31;
    extern "C" {
        fn getauxval(kind: c_ulong) -> c_ulong;
    }
    // SAFETY: Linux 在初始栈上提供以零结尾的文件名，检查非空后立即复制。
    unsafe {
        if getauxval(AT_SECURE) != 0 {
            return None;
        }
        let name = getauxval(AT_EXECFN);
        if name == 0 {
            return None;
        }
        let bytes = CStr::from_ptr(name as *const _).to_bytes();
        Some(PathBuf::from(OsStr::from_bytes(bytes)))
    }
}

#[cfg(not(target_os = "linux"))]
pub fn own_image() -> io::Result<File> {
    File::open(std::env::current_exe()?)
}

pub fn stage(to: &Path) -> io::Result<(File, PathBuf)> {
    let dir = to
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // 短名与成品名无关，创建时由 umask 决定最终权限。
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true).mode(0o777);
    let mut last = io::ErrorKind::AlreadyExists.into();
    for n in 0..16 {
        let path = dir.join(format!(".x-exe-{}-{n}.tmp", std::process::id()));
        if path.file_name() == to.file_name() {
            continue;
        }
        match options.open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

pub fn publish(staged: &Path, to: &Path) -> io::Result<()> {
    fs::rename(staged, to).inspect_err(|_| {
        let _ = fs::remove_file(staged);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn directory(case: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("x-seal-{case}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    fn staged(to: &Path) -> PathBuf {
        let (mut file, path) = stage(to).unwrap();
        file.write_all(b"new").unwrap();
        path
    }

    #[test]
    fn unique_executable_files_beside_long_destination() {
        let dir = directory("stage");
        let to = dir.join("x".repeat(250));
        let a = staged(&to);
        let b = staged(&to);
        assert_ne!(a, b);
        for p in [&a, &b] {
            assert_eq!(p.parent(), Some(dir.as_path()));
            assert_ne!(fs::metadata(p).unwrap().permissions().mode() & 0o100, 0);
        }
        fs::remove_file(b).unwrap();
        publish(&a, &to).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"new");
        fs::remove_file(to).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn replace_file_and_clean_up_on_failure() {
        let dir = directory("replace");
        let to = dir.join("pick");
        fs::write(&to, b"old").unwrap();
        publish(&staged(&to), &to).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"new");
        fs::remove_file(&to).unwrap();
        fs::create_dir(&to).unwrap();
        let path = staged(&to);
        assert!(publish(&path, &to).is_err());
        assert!(!path.try_exists().unwrap());
        assert!(to.is_dir());
        fs::remove_dir(to).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn replace_link_not_target() {
        let dir = directory("link");
        let to = dir.join("pick");
        let old = dir.join("old");
        fs::write(&old, b"old").unwrap();
        symlink(&old, &to).unwrap();
        publish(&staged(&to), &to).unwrap();
        assert!(fs::symlink_metadata(&to).unwrap().is_file());
        assert_eq!(fs::read(&to).unwrap(), b"new");
        assert_eq!(fs::read(&old).unwrap(), b"old");
        fs::remove_file(to).unwrap();
        fs::remove_file(old).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn own_header_matches_executable() {
        let mut own = [0; 4];
        let mut current = [0; 4];
        own_image().unwrap().read_exact(&mut own).unwrap();
        File::open(std::env::current_exe().unwrap())
            .unwrap()
            .read_exact(&mut current)
            .unwrap();
        assert_eq!(own, current);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn initial_path_opens() {
        File::open(started_as().unwrap()).unwrap();
    }
}
