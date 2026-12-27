//! Bind a fresh editor under the same OS lock as the credential change.
//! The read-only Configuration host never receives the writable Files object.
use super::{why, PublicationPlan, Result};
use serde_json::json;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use x_agent::{Response, Tools};
use x_files::objects::{Rights, Root};
use x_runtime::{Allow, Runtime, StrandId};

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

    pub(super) fn writer(&self, bin: &Path) -> Result<Writer> {
        let (lock, unchanged) = self.lock()?;
        if !unchanged {
            return Err("另一个窗口已更改设置。请重新打开 IDE，再核对配置。".into());
        }
        let home = self.path.parent().ok_or("设置目录无效。")?;
        let (rt, id) = editor(bin, home)?;
        Ok(Writer {
            rt,
            id,
            _lock: lock,
        })
    }

    pub(super) fn publish(&mut self, writer: &Writer, plan: &PublicationPlan) -> Result<Receipt> {
        const UNCERTAIN: &str = "设置保存结果未确认，请重新打开 IDE 并核对设置与凭据。";
        if !self.unchanged()? {
            return Err("设置已更改，请重新打开 IDE。".into());
        }
        let number = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(why)?
                .as_micros(),
        )
        .map_err(why)?;
        let request = json!({"windows":true,"number":number,"plan":plan});
        let Response::Value(result) = Tools::bind(&writer.rt, writer.id)
            .map_err(why)?
            .call_within("publish_locked", &request.to_string(), None, Some(WAIT))
            .map_err(|_| UNCERTAIN)?
        else {
            return Err(UNCERTAIN.into());
        };
        let saved = result.get("ok").ok_or(UNCERTAIN)?;
        let evidence = &saved["evidence"];
        let warning = match saved.get("warning") {
            Some(value) if value.is_null() => false,
            Some(value) if value.is_object() => true,
            _ => return Err(UNCERTAIN.into()),
        };
        let data = plan.proposed.content.as_bytes();
        if evidence["visible"] != true
            || evidence["file_synced"] != true
            || evidence["directory_synced"] != !warning
            || read(&self.path)?.as_deref() != Some(data)
            || read(&self.path.with_extension("generation"))?.as_deref()
                != Some(self.generation.as_bytes())
        {
            return Err(UNCERTAIN.into());
        }
        let backup = if plan.proposed.backup {
            let name = format!("settings-{number}.bak");
            let file = self.path.with_file_name(&name);
            if saved["backup"] != name || self.bytes.is_none() || read(&file)? != self.bytes {
                return Err(UNCERTAIN.into());
            }
            Some(file.display().to_string())
        } else if saved.get("backup").is_some_and(|name| name.is_null()) {
            None
        } else {
            return Err(UNCERTAIN.into());
        };
        self.bytes = Some(data.to_owned());
        self.damaged = false;
        Ok(Receipt { backup, warning })
    }
}

// Keep the lock through the read-only controller's acknowledgment and any
// key removal. Drop the runtime before releasing the lock, even on failure.
pub(super) struct Writer {
    rt: Runtime,
    id: StrandId,
    _lock: fs::File,
}

pub(super) struct Receipt {
    pub backup: Option<String>,
    pub warning: bool,
}

const EDITOR: &str = "controller.Editor";
const WAIT: Duration = Duration::from_secs(10);

pub(super) fn check_editor(bin: &Path) -> Result<()> {
    let temp = tempfile::tempdir().map_err(why)?;
    editor(bin, temp.path())?;
    Ok(())
}

fn editor(bin: &Path, home: &Path) -> Result<(Runtime, StrandId)> {
    let home = std::path::absolute(home).map_err(why)?;
    let rt = Runtime::new().map_err(why)?;
    rt.allow(
        EDITOR,
        "home",
        Allow::Folder {
            dir: home.clone(),
            can_write: false,
        },
        false,
        WAIT,
    )
    .map_err(why)?;
    let root = Root::directory(
        &home,
        Rights {
            write: true,
            ..Default::default()
        },
    )
    .map_err(why)?;
    rt.allow_files(EDITOR, "files", root, WAIT).map_err(why)?;
    let id = rt.weave(&bin.join("controller.Editor.xs")).map_err(why)?;
    if !rt.run_until(WAIT, |r| !r.has_pending())
        || rt.strand_name(id).as_deref() != Some(EDITOR)
        || !Tools::bind(&rt, id).map_err(why)?.document()["tools"]
            .as_array()
            .is_some_and(|tools| tools.iter().any(|t| t["name"] == "publish_locked"))
    {
        return Err("设置写入组件无效，请检查完整的桌面包。".into());
    }
    Ok((rt, id))
}
