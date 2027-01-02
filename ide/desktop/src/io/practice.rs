//! A private copy of an application's saved data for one trial run.
//! The trial never sees the original folder, and the copy goes with its process.
use super::Result;
use crate::place;
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime},
};

const HELD: &str = "in-use";
const DATA: &str = "data";

pub(super) struct Practice {
    // Released first, so that the folder can be removed.
    _held: File,
    folder: tempfile::TempDir,
}

type Stamp = Vec<(PathBuf, u64, SystemTime)>;

impl Practice {
    pub(super) fn make(root: &Path, desk: &Path, app: &str) -> Result<Self> {
        if !place::label(app) {
            return Err(x_ide_text::t!("应用名无效，没有复制数据。").into());
        }
        let failed = |e: io::Error| x_ide_text::t!("无法复制应用数据，没有试运行。{1}", e);
        sweep(root);
        let base = root.join("trial");
        fs::create_dir_all(&base).map_err(failed)?;
        let folder = tempfile::Builder::new()
            .prefix("run-")
            .tempdir_in(&base)
            .map_err(failed)?;
        let held = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(folder.path().join(HELD))
            .map_err(failed)?;
        let made = Self {
            _held: held,
            folder,
        };
        made.fill(&desk.join("data").join(app)).map_err(failed)?;
        Ok(made)
    }

    pub(super) fn state(&self) -> PathBuf {
        self.folder.path().join(DATA)
    }

    /// The program may be open elsewhere and saving. Each file is replaced as a
    /// whole, so only a change between two files needs another try.
    fn fill(&self, from: &Path) -> io::Result<()> {
        let to = self.state();
        for _ in 0..5 {
            let _ = fs::remove_dir_all(&to);
            fs::create_dir(&to)?;
            let before = saved(from)?;
            match before.iter().try_for_each(|(file, ..)| bring(file, &to)) {
                Ok(()) if saved(from)? == before => return Ok(()),
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => thread::sleep(Duration::from_millis(60)),
            }
        }
        Err(io::Error::other(x_ide_text::t!("数据一直在变化，请稍后再试。")))
    }
}

fn saved(folder: &Path) -> io::Result<Stamp> {
    let entries = match fs::read_dir(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let about = entry.metadata()?;
        if about.is_file() && path.extension().is_some_and(|e| e == "keep") {
            files.push((path, about.len(), about.modified()?));
        }
    }
    files.sort();
    Ok(files)
}

/// `fs::copy` would block the running program from replacing its file.
fn bring(file: &Path, to: &Path) -> io::Result<()> {
    let mut from = File::open(file)?;
    let name = file.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    io::copy(&mut from, &mut File::create_new(to.join(name))?)?;
    Ok(())
}

/// Remove copies left behind by a window that ended without cleaning up.
pub(crate) fn sweep(root: &Path) {
    for entry in fs::read_dir(root.join("trial"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let folder = entry.path();
        // Another window that is still using its copy keeps this file closed to us.
        let free = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(folder.join(HELD))
            .is_ok();
        if free {
            // The marker goes last, or a failure here could never be retried.
            let data = folder.join(DATA);
            if !data.exists() || fs::remove_dir_all(&data).is_ok() {
                let _ = fs::remove_dir_all(&folder);
            }
        }
    }
}
