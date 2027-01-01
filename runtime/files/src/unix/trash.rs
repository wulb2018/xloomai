//! 放进回收站，按 FreeDesktop 的规定（Trash specification 1.0），桌面上能看到、能还原。
use super::*;
use std::fs::{self, DirBuilder, OpenOptions};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

pub fn put(dir: &Dir, name: &str) -> Res<()> {
    let from = text(name.as_bytes())?;
    let disk = dir.stat(&from)?.st_dev;
    let above = dir.path()?;
    let path = above.join(name);
    let no_bin = |why: io::Error| {
        let kind = Legacy::Failed(format!(
            "{} cannot be moved to the trash, so it was not deleted: {why}",
            path.display()
        ));
        Fault::from(why).remap(kind)
    };
    let (bin, shown) = bin(&above, &path, disk as u64).map_err(no_bin)?;
    let info = format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        escaped(&shown),
        now()
    );
    let files = text(bin.join("files").as_os_str().as_bytes())?;
    let files = Dir(open(AT_FDCWD, &files, FOLDER, 0).map_err(no_bin)?);
    for n in 1.. {
        let new = match n {
            1 => name.to_owned(),
            n => format!("{name}.{n}"),
        };
        let note = bin.join("info").join(format!("{new}.trashinfo"));
        let made = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&note);
        let mut made = match made {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            made => made.map_err(no_bin)?,
        };
        let done = made.write_all(info.as_bytes()).and_then(|_| {
            let new = CString::new(new)?;
            move_file(dir, &from, &files, &new)
        });
        let Err(e) = done else { return Ok(()) };
        let _ = fs::remove_file(&note);
        if e.raw_os_error() != Some(libc::EEXIST) {
            return Err(no_bin(e));
        }
    }
    unreachable!()
}

/// 用哪个回收站，和写在说明里的原来的位置。
fn bin(above: &Path, path: &Path, disk: u64) -> io::Result<(PathBuf, PathBuf)> {
    let folder = |p: &Path| DirBuilder::new().recursive(true).mode(0o700).create(p);
    let ready = |bin: PathBuf| {
        folder(&bin.join("files"))?;
        folder(&bin.join("info"))?;
        Ok::<_, io::Error>(bin)
    };
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    if let Some(data) = home.filter(|p| p.is_absolute()) {
        let there = data.ancestors().find_map(|p| fs::metadata(p).ok());
        if there.is_some_and(|m| m.dev() == disk) {
            return Ok((ready(data.join("Trash"))?, path.into()));
        }
    }
    // 别的磁盘用它自己根上的回收站。
    let on_disk = |p: &&Path| fs::metadata(p).is_ok_and(|m| m.dev() == disk);
    let top = above.ancestors().take_while(on_disk).last();
    let top = top.ok_or_else(|| io::Error::other("cannot find the root of the disk"))?;
    let inner = path.strip_prefix(top).unwrap_or(path).to_path_buf();
    let user = unsafe { libc::getuid() };
    let shared = top.join(".Trash");
    if fs::symlink_metadata(&shared).is_ok_and(|m| m.is_dir() && m.mode() & libc::S_ISVTX != 0) {
        if let Ok(bin) = ready(shared.join(user.to_string())) {
            return Ok((bin, inner));
        }
    }
    let own = top.join(format!(".Trash-{user}"));
    folder(&own)?;
    let real = fs::symlink_metadata(&own)?;
    if !real.is_dir() || real.uid() != user {
        return Err(io::Error::other(format!(
            "{} belongs to another user",
            own.display()
        )));
    }
    Ok((ready(own)?, inner))
}

fn escaped(path: &Path) -> String {
    let mut out = String::new();
    for &b in path.as_os_str().as_bytes() {
        match b {
            b'/' | b'-' | b'_' | b'.' | b'~' => out.push(b.into()),
            b if b.is_ascii_alphanumeric() => out.push(b.into()),
            b => out += &format!("%{b:02X}"),
        }
    }
    out
}

/// 当地时间。
fn now() -> String {
    let t = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut t = std::mem::zeroed();
        libc::localtime_r(&now, &mut t);
        t
    };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min,
        t.tm_sec
    )
}
