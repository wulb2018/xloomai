//! Settings I/O only. Policy and identifier allocation live in xide.Settings.
use super::{why, Result};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
};

pub(super) struct Document {
    path: PathBuf,
    bytes: Option<Vec<u8>>,
    pub(super) generation: String,
    pub(super) damaged: bool,
}

fn read(path: &PathBuf) -> Result<Option<Vec<u8>>> {
    match fs::File::open(path) {
        Ok(file) => {
            let mut data = Vec::new();
            file.take(1048577).read_to_end(&mut data).map_err(why)?;
            if data.len() > 1048576 {
                return Err("设置文件超过 1 MiB。".into());
            }
            Ok(Some(data))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(why(e)),
    }
}

// A save may change only a credential, leaving settings.json byte-identical.
// Publish a new local generation under settings.lock before changing either store.
fn rotate(path: &std::path::Path) -> Result<String> {
    let id = format!(
        "{:?}",
        unsafe { windows::Win32::System::Com::CoCreateGuid() }.map_err(why)?
    );
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("设置目录无效。")?).map_err(why)?;
    temp.write_all(id.as_bytes()).map_err(why)?;
    temp.as_file().sync_all().map_err(why)?;
    temp.persist(path.with_extension("generation"))
        .map_err(why)?;
    Ok(id)
}

impl Document {
    pub(super) fn load(
        path: PathBuf,
        read_snapshot: impl FnOnce() -> Result<serde_json::Value>,
    ) -> Result<(Self, serde_json::Value)> {
        let guard = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))
            .map_err(why)?;
        guard
            .try_lock()
            .map_err(|_| "另一个窗口正在保存设置，请稍后再试。")?;
        let generation = match read(&path.with_extension("generation"))? {
            Some(raw)
                if raw.len() == 36 && raw.iter().all(|b| b.is_ascii_hexdigit() || *b == b'-') =>
            {
                String::from_utf8(raw).map_err(why)?
            }
            _ => rotate(&path)?,
        };
        let bytes = read(&path)?;
        let snapshot = read_snapshot()?;
        if read(&path)? != bytes {
            return Err("读取期间设置已更改，请重新打开 IDE。".into());
        }
        let damaged = snapshot["state"] == "damaged";
        Ok((
            Self {
                path,
                generation,
                bytes,
                damaged,
            },
            snapshot,
        ))
    }

    pub(super) fn lock(&self) -> Result<(fs::File, bool)> {
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.path.with_extension("lock"))
            .map_err(why)?;
        lock.try_lock()
            .map_err(|_| "另一个窗口正在保存设置，稍后再试。")?;
        let unchanged = self.unchanged()?;
        Ok((lock, unchanged))
    }

    // Re-read before releasing a result. The cooperative lock alone cannot
    // prevent replacement by an external editor.
    pub(in crate::bridge) fn unchanged(&self) -> Result<bool> {
        Ok(read(&self.path)? == self.bytes
            && read(&self.path.with_extension("generation"))?.as_deref()
                == Some(self.generation.as_bytes()))
    }

    pub(super) fn invalidate(&mut self) -> Result<()> {
        self.generation = rotate(&self.path)?;
        Ok(())
    }

    pub(super) fn replace(&mut self, bytes: Vec<u8>, backup: bool) -> Result<Option<String>> {
        let parent = self.path.parent().ok_or("设置目录无效。")?;
        let mut next = tempfile::NamedTempFile::new_in(parent).map_err(why)?;
        next.write_all(&bytes).map_err(why)?;
        next.as_file().sync_all().map_err(why)?;
        let mut saved = None;
        if backup {
            let original = self.bytes.as_ref().ok_or("未找到待备份文件。")?;
            let mut copy = tempfile::Builder::new()
                .prefix("settings-")
                .suffix(".bak")
                .tempfile_in(parent)
                .map_err(why)?;
            copy.write_all(original).map_err(why)?;
            copy.as_file().sync_all().map_err(why)?;
            if fs::read(copy.path()).map_err(why)? != *original {
                return Err("设置备份核对失败，未替换原件。".into());
            }
            let (_, path) = copy.keep().map_err(why)?;
            saved = Some(path.display().to_string());
        }
        if read(&self.path)? != self.bytes {
            return Err("设置已更改，请重新打开 IDE。".into());
        }
        next.persist(&self.path).map_err(why)?;
        if read(&self.path)?.as_ref() != Some(&bytes) {
            return Err("设置保存结果未确认，请重新打开 IDE。".into());
        }
        self.bytes = Some(bytes);
        self.damaged = false;
        Ok(saved)
    }
}
