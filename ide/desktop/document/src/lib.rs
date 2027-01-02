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
pub struct Evidence {
    path: String,
    stamp: String,
    #[serde(default)]
    change: bool,
}

pub struct Pinned {
    _parents: Vec<File>,
    _file: Option<File>,
    change: Option<Evidence>,
}

fn inspect(path: &str, approved: bool, allow_vacant: bool) -> io::Result<(String, Pinned)> {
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
    let parent = file_identity(parents.last().ok_or_else(invalid)?)?;
    let file = match options
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(prefix.join(leaf))
    {
        Ok(file) => file,
        Err(e) if allow_vacant && e.kind() == io::ErrorKind::NotFound => {
            return Ok((
                serde_json::to_string(&("vacant", parent))?,
                Pinned {
                    _parents: parents,
                    _file: None,
                    change: None,
                },
            ));
        }
        Err(e) => return Err(e),
    };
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
        parent,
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
            _file: Some(file),
            change: None,
        },
    ))
}

fn check_name(name: &str) -> io::Result<()> {
    if name.is_empty() || name.ends_with([' ', '.']) || name.contains([':', '\\', '\0']) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

/// Capture local identity without opening the contents. Use forward slashes.
/// A vacant final name may be reviewed for creation. Its parent must exist.
pub fn observe(path: &str, allow_vacant: bool) -> Result<String, String> {
    inspect(path, false, allow_vacant)
        .map(|v| v.0)
        .map_err(|_| x_ide_text::t!("无法取得本机文件身份。").into())
}

impl Evidence {
    pub fn pin(self) -> Result<Pinned, String> {
        match inspect(&self.path, !self.change, self.change) {
            Ok((actual, mut guard)) if actual == self.stamp => {
                if self.change {
                    // Rename and recycle require a movable leaf. Keep parents
                    // locked, then compare the leaf again at dispatch.
                    guard.change = Some(self);
                }
                Ok(guard)
            }
            _ => Err(x_ide_text::t!("文件已变化或无法锁定，请重新申请。").into()),
        }
    }
}

impl Pinned {
    /// Check again after the child has started. A separate writer can still
    /// race a later path-based OS operation. This is not an atomic replace.
    pub fn verify(&self) -> Result<(), String> {
        if let Some(review) = self.change.as_ref() {
            if observe(&review.path, true)? != review.stamp {
                return Err(x_ide_text::t!("文件已变化，请重新申请。").into());
            }
        }
        Ok(())
    }
}

/// Hold a reviewed file and all parents during native decoding. This operation
/// does not carry out consent checks. The caller owns that decision.
pub fn pin_for_read(path: &str) -> io::Result<Pinned> {
    inspect(&path.replace('\\', "/"), true, false).map(|(_, pinned)| pinned)
}
