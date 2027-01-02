//! Bind a fresh editor under the same OS lock as the credential change.
//! The read-only Configuration host never receives the writable Files object.
use super::{why, PublicationPlan, Result};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use x_agent::{Response, Tools};
use x_files::objects::{Rights, Root};
use x_runtime::{Allow, Runtime, StrandId};

use x_control_host::revision::{Guard, Snapshot};

pub(super) struct Document {
    version: Snapshot,
    pub(super) damaged: bool,
}

impl Document {
    pub(super) fn load(
        path: PathBuf,
        read_snapshot: impl FnOnce() -> Result<serde_json::Value>,
    ) -> Result<(Self, serde_json::Value)> {
        let (version, snapshot) = Snapshot::open(&path, 1048576, read_snapshot)?;
        let damaged = snapshot["state"] == "damaged";
        Ok((Self { version, damaged }, snapshot))
    }

    pub(super) fn generation(&self) -> &str {
        self.version.generation()
    }

    pub(super) fn lock(&self) -> Result<(fs::File, bool)> {
        let (guard, unchanged) = self.version.lock()?;
        Ok((guard.into_file(), unchanged))
    }

    pub(super) fn unchanged(&self) -> Result<bool> {
        self.version.unchanged()
    }

    pub(super) fn invalidate(&mut self, writer: &mut Writer) -> Result<()> {
        self.version.invalidate(&mut writer.lock)
    }

    pub(super) fn writer(&self, bin: &Path) -> Result<Writer> {
        let (lock, unchanged) = self.version.lock()?;
        if !unchanged {
            return Err(x_ide_text::t!("另一个窗口已更改设置。请重新打开 IDE，再核对配置。").into());
        }
        let home = self.version.path().parent().ok_or(x_ide_text::t!("设置目录无效。"))?;
        let (rt, id) = editor(bin, home)?;
        Ok(Writer { rt, id, lock })
    }

    pub(super) fn publish(
        &mut self,
        writer: &mut Writer,
        plan: &PublicationPlan,
        profiles: &mut super::Host,
        revision: i64,
    ) -> Result<Receipt> {
        let uncertain: &str = x_ide_text::t!("设置保存结果未确认，请重新打开 IDE 并核对设置与凭据。");
        if !self.unchanged()? {
            return Err(x_ide_text::t!("设置已更改，请重新打开 IDE。").into());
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
            .map_err(|_| uncertain)?
        else {
            return Err(uncertain.into());
        };
        let saved = result.get("ok").ok_or(uncertain)?;
        let backup = plan.proposed.backup.then(|| {
            self.version
                .path()
                .with_file_name(format!("settings-{number}.bak"))
        });
        self.version
            .confirm(
                &mut writer.lock,
                plan.proposed.content.as_bytes(),
                backup.as_deref(),
            )
            .map_err(|_| uncertain)?;
        let response = profiles
            .profile(
                "desktop_published",
                json!({
                    "expected":revision, "number":number, "saved":saved
                }),
            )
            .map_err(|_| uncertain)?;
        let ack: Acknowledgement = serde_json::from_value(response).map_err(|_| uncertain)?;
        if Some(ack.revision) != revision.checked_add(1) || ack.restart != plan.proposed.restart {
            return Err(uncertain.into());
        }
        self.damaged = false;
        Ok(Receipt {
            backup: backup.map(|file| file.display().to_string()),
            warning: ack.warning,
            restart: ack.restart,
            revision: ack.revision,
        })
    }
}

// Keep the lock through the read-only controller's acknowledgment and any
// key removal. Drop the runtime before releasing the lock, even on failure.
pub(super) struct Writer {
    rt: Runtime,
    id: StrandId,
    lock: Guard,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Acknowledgement {
    revision: i64,
    warning: bool,
    restart: bool,
}

pub(super) struct Receipt {
    pub revision: i64,
    pub restart: bool,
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
    let id = rt.weave(&crate::language::image(bin, "controller.Editor.xs")).map_err(why)?;
    if !rt.run_until(WAIT, |r| !r.has_pending())
        || rt.strand_name(id).as_deref() != Some(EDITOR)
        || !Tools::bind(&rt, id).map_err(why)?.document()["tools"]
            .as_array()
            .is_some_and(|tools| tools.iter().any(|t| t["name"] == "publish_locked"))
    {
        return Err(x_ide_text::t!("设置写入组件无效，请检查完整的桌面包。").into());
    }
    Ok((rt, id))
}
