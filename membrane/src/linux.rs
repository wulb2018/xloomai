//! Linux SDK 在 /dev/shm 使用用户私有的 tmpfs 文件。创建者关闭后取消名字。
use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io,
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    ptr,
};
extern "C" {
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
    fn munmap(p: *mut c_void, len: usize) -> i32;
    fn geteuid() -> u32;
}
pub struct Guard<'a>(&'a File);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
pub struct View {
    pub ptr: *mut u8,
    file: File,
    size: usize,
    owner: Option<String>,
}
// 仅在 Segment 的互斥量下访问视图，进程间另持文件锁。
unsafe impl Send for View {}
impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            munmap(self.ptr.cast(), self.size);
        }
        if let Some(path) = &self.owner {
            let _ = std::fs::remove_file(path);
        }
    }
}
impl View {
    pub fn lock(&self) -> io::Result<Guard<'_>> {
        self.file.lock()?;
        Ok(Guard(&self.file))
    }
    pub fn connect(name: &str, size: Option<usize>, write: bool) -> io::Result<(Self, usize)> {
        let path = format!(
            "/dev/shm/xloom.{}.{}",
            unsafe { geteuid() },
            name.strip_prefix("Local\\").unwrap()
        );
        let file = OpenOptions::new()
            .read(true)
            .write(write)
            .create_new(size.is_some())
            .mode(0o600)
            .custom_flags(0o400000) // O_NOFOLLOW
            .open(&path)?;
        let setup = || -> io::Result<(*mut u8, usize)> {
            file.lock()?;
            let _guard = Guard(&file);
            let n = if let Some(n) = size {
                file.set_len(n as u64)?;
                n
            } else {
                use std::os::unix::fs::MetadataExt;
                let meta = file.metadata()?;
                if !meta.is_file()
                    || meta.uid() != unsafe { geteuid() }
                    || meta.len() == 0
                    || meta.len() > isize::MAX as u64
                {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                meta.len() as usize
            };
            let p = unsafe {
                mmap(
                    ptr::null_mut(),
                    n,
                    if write { 3 } else { 1 },
                    1,
                    file.as_raw_fd(),
                    0,
                )
            };
            if p as isize == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok((p.cast(), n))
        };
        let (ptr, n) = setup().inspect_err(|_| {
            if size.is_some() {
                let _ = std::fs::remove_file(&path);
            }
        })?;
        Ok((
            Self {
                ptr,
                file,
                size: n,
                owner: size.map(|_| path),
            },
            n,
        ))
    }
}
