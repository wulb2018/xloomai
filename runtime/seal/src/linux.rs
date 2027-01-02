use std::os::unix::fs::OpenOptionsExt;
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

pub fn own_image() -> io::Result<File> {
    #[cfg(target_os = "linux")]
    {
        File::open("/proc/self/exe")
    }
    #[cfg(not(target_os = "linux"))]
    File::open(std::env::current_exe()?)
}

pub fn stage(to: &Path) -> io::Result<(File, PathBuf)> {
    super::temporary(
        to,
        OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o777),
    )
}

pub fn publish(staged: &Path, to: &Path) -> io::Result<()> {
    fs::rename(staged, to).inspect_err(|_| {
        let _ = fs::remove_file(staged);
    })
}
