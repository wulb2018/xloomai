//! Opaque, per-review evidence for a local file. Never inspect the content
//! before approval or keep a handle while the user is deciding.
use serde::Deserialize;
use std::{
    fs::File,
    io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    os::windows::io::AsRawHandle,
    path::PathBuf,
};
use windows_sys::Win32::Storage::FileSystem::{
    FileBasicInfo, GetDriveTypeW, GetFileInformationByHandleEx, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use x_files::objects::file_identity;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Evidence {
    path: String,
    stamp: String,
}

pub(super) struct Pinned {
    _parents: Vec<File>,
    _file: File,
}

fn inspect(path: &str, approved: bool) -> io::Result<(String, Pinned)> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    // The X path policy supplies canonical separators. Do not normalize an
    // alias, follow a junction, or probe a network drive on a model request.
    let (drive, tail) = path.split_once(":/").ok_or_else(invalid)?;
    if drive.len() != 1 || !drive.as_bytes()[0].is_ascii_alphabetic() {
        return Err(invalid());
    }
    let volume = [u16::from(drive.as_bytes()[0]), 58, 92, 0];
    // SAFETY: a NUL-terminated drive root. Only removable and fixed disks.
    if !matches!(unsafe { GetDriveTypeW(volume.as_ptr()) }, 2 | 3) {
        return Err(invalid());
    }
    let mut parts = tail.split('/');
    let leaf = parts.next_back().ok_or_else(invalid)?;
    let mut prefix = PathBuf::from(format!("{drive}:\\"));
    let mut parents = Vec::new();
    loop {
        let parent = File::options()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(&prefix)?;
        let info = parent.metadata()?;
        if !info.is_dir() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid());
        }
        parents.push(parent);
        let Some(part) = parts.next() else { break };
        check_name(part)?;
        prefix.push(part);
    }
    check_name(leaf)?;
    let mut options = File::options();
    if approved {
        options.read(true).share_mode(FILE_SHARE_READ);
    } else {
        options.access_mode(FILE_READ_ATTRIBUTES);
    }
    let file = options
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(prefix.join(leaf))?;
    let info = file.metadata()?;
    if !info.is_file() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(invalid());
    }
    // LastWriteTime alone can be restored by an ordinary file copy.
    let mut basic = FILE_BASIC_INFO::default();
    // SAFETY: file is open and the destination matches FileBasicInfo in type and size.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            (&raw mut basic).cast(),
            std::mem::size_of_val(&basic) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let stamp = serde_json::to_string(&(
        file_identity(parents.last().ok_or_else(invalid)?)?,
        file_identity(&file)?,
        basic.CreationTime,
        basic.LastWriteTime,
        basic.ChangeTime,
        info.file_size(),
    ))?;
    Ok((
        stamp,
        Pinned {
            _parents: parents,
            _file: file,
        },
    ))
}

fn check_name(name: &str) -> io::Result<()> {
    if name.is_empty() || name.ends_with([' ', '.']) || name.contains([':', '\\', '\0']) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

pub(super) fn observe(path: &str) -> Result<String, String> {
    inspect(path, false)
        .map(|v| v.0)
        .map_err(|_| "无法取得本机文件身份。".into())
}

impl Evidence {
    pub(super) fn pin(self) -> Result<Pinned, String> {
        match inspect(&self.path, true) {
            Ok((actual, guard)) if actual == self.stamp => Ok(guard),
            _ => Err("文件已变化或无法锁定，请重新申请。".into()),
        }
    }
}
