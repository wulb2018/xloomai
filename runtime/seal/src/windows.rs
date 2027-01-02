use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

pub fn own_image() -> io::Result<File> {
    File::open(std::env::current_exe()?)
}

pub fn stage(to: &Path) -> io::Result<(File, PathBuf)> {
    super::temporary(
        to,
        OpenOptions::new().read(true).write(true).create_new(true),
    )
}

pub fn publish(staged: &Path, to: &Path) -> io::Result<()> {
    fs::rename(staged, to).inspect_err(|_| {
        let _ = fs::remove_file(staged);
    })
}
