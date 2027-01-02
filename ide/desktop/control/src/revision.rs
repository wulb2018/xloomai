//! A bounded snapshot and generation marker for one private, local file.
//! All cooperating writers use the same lock, including writers that change
//! related state without changing the bytes of the file itself.
use super::{why, Result};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub struct Snapshot {
    path: PathBuf,
    limit: usize,
    bytes: Option<Vec<u8>>,
    generation: String,
}

/// Owns the exclusive, nonblocking OS lock until dropped.
pub struct Guard {
    file: fs::File,
    publication: Option<String>,
    path: PathBuf,
}

impl Guard {
    /// Keep only the read lease, without the ability to update a snapshot.
    pub fn into_file(self) -> fs::File {
        self.file
    }
}

fn lock(path: &Path) -> Result<Guard> {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))
        .map_err(why)?;
    file.try_lock()
        .map_err(|_| x_ide_text::t!("无法取得文件锁，请稍后再试。"))?;
    Ok(Guard {
        file,
        publication: None,
        path: path.to_owned(),
    })
}

/// Read one bounded file without creating a lock or generation marker.
pub fn read(path: &Path, limit: usize) -> Result<Option<Vec<u8>>> {
    match fs::File::open(path) {
        Ok(file) => {
            let mut data = Vec::new();
            file.take((limit as u64).saturating_add(1))
                .read_to_end(&mut data)
                .map_err(why)?;
            if data.len() > limit {
                return Err(x_ide_text::t!("文件大小超出读取上限。").into());
            }
            Ok(Some(data))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(why(e)),
    }
}

fn marker(path: &Path) -> Result<Option<String>> {
    let Some(raw) = read(&path.with_extension("generation"), 1048576)? else {
        return Ok(None);
    };
    if raw.len() != 36
        || !raw.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
    {
        return Ok(None);
    }
    String::from_utf8(raw).map(Some).map_err(why)
}

/// Replace one file in a private directory. This syncs the new file but
/// does not sync the directory or establish a multi-writer transaction.
pub fn publish(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(x_ide_text::t!("文件目录无效。"))?).map_err(why)?;
    temp.write_all(bytes).map_err(why)?;
    temp.as_file().sync_all().map_err(why)?;
    temp.persist(path).map_err(why)?;
    Ok(())
}

fn rotate(path: &Path) -> Result<String> {
    // Preserve the original 36-byte GUID format across platforms.
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).map_err(why)?;
    raw[6] = (raw[6] & 0x0f) | 0x40;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    let hex = format!("{:032X}", u128::from_be_bytes(raw));
    let id = format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    );
    publish(&path.with_extension("generation"), id.as_bytes())?;
    Ok(id)
}

impl Snapshot {
    /// The embedding application reserves the two sibling extensions
    /// .lock and .generation. The callback runs under the same lock.
    pub fn open<T>(
        path: &Path,
        limit: usize,
        inspect: impl FnOnce() -> Result<T>,
    ) -> Result<(Self, T)> {
        let path = std::path::absolute(path).map_err(why)?;
        if path.file_name().is_none()
            || path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                e.eq_ignore_ascii_case("lock") || e.eq_ignore_ascii_case("generation")
            })
        {
            return Err(x_ide_text::t!("文件与版本记录路径冲突。").into());
        }
        let _guard = lock(&path)?;
        let generation = match marker(&path)? {
            Some(id) => id,
            None => rotate(&path)?,
        };
        let bytes = read(&path, limit)?;
        let state = Self {
            path,
            limit,
            bytes,
            generation,
        };
        let result = inspect()?;
        if !state.unchanged()? {
            return Err(x_ide_text::t!("读取期间文件或版本已更改，请重新打开。").into());
        }
        Ok((state, result))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn generation(&self) -> &str {
        &self.generation
    }

    pub fn lock(&self) -> Result<(Guard, bool)> {
        let guard = lock(&self.path)?;
        Ok((guard, self.unchanged()?))
    }

    pub fn unchanged(&self) -> Result<bool> {
        Ok(read(&self.path, self.limit)? == self.bytes
            && marker(&self.path)?.as_deref() == Some(self.generation()))
    }

    /// Publish a fresh marker before changing either the file or related state.
    pub fn invalidate(&mut self, guard: &mut Guard) -> Result<()> {
        if guard.path != self.path || guard.publication.is_some() || !self.unchanged()? {
            return Err(x_ide_text::t!("文件或版本已更改，不能发布。").into());
        }
        self.generation = rotate(&self.path)?;
        guard.publication = Some(self.generation.clone());
        Ok(())
    }

    /// Accept an already published file only after verifying the same generation,
    /// the exact bytes, and, if requested, the original bytes in its backup.
    pub fn confirm(&mut self, guard: &mut Guard, data: &[u8], backup: Option<&Path>) -> Result<()> {
        if guard.path != self.path
            || guard.publication.take().as_deref() != Some(self.generation())
            || data.len() > self.limit
        {
            return Err(x_ide_text::t!("发布与文件锁或大小限制不符。").into());
        }
        if let Some(file) = backup {
            if file.parent() != self.path.parent()
                || file == self.path
                || self.bytes.is_none()
                || read(file, self.limit)? != self.bytes
            {
                return Err(x_ide_text::t!("无法核对备份。").into());
            }
        }
        if read(&self.path, self.limit)?.as_deref() != Some(data)
            || marker(&self.path)?.as_deref() != Some(self.generation())
        {
            return Err(x_ide_text::t!("文件发布结果未确认。").into());
        }
        self.bytes = Some(data.to_owned());
        Ok(())
    }
}
