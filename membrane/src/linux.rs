//! Linux SDK 在 /dev/shm 使用用户私有的 tmpfs 文件。创建者关闭后取消名字。
//!
//! 文件前面是数据，偏移 0 就是数据的第一个字节；最后一段是说明。中间的空洞不占内存。
use crate::Header;
use std::{
    ffi::{c_long, c_void},
    fs::{File, OpenOptions},
    io,
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    ptr,
    sync::atomic::{
        AtomicU32,
        Ordering::{Relaxed, SeqCst},
    },
    time::Duration,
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
    fn syscall(number: c_long, ...) -> c_long;
}
#[cfg(target_arch = "x86_64")]
const FUTEX: c_long = 202;
#[cfg(target_arch = "aarch64")]
const FUTEX: c_long = 98;
// 不用私有标志，因为等待者和写入方在不同的进程里。
const FUTEX_WAIT: i32 = 0;
const FUTEX_WAKE: i32 = 1;
/// 说明从它的整数倍开始。取各种页大小里最大的 64 KiB，换机器不用改格式。
const UNIT: u64 = 0x10000;

/// 本进程的启动时刻，从开机算起的时钟滴答。
pub fn process_born() -> u64 {
    // 第二项是带括号的程序名，里面可能有空格，所以从最后一个括号后面数。
    std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|s| {
            s.rsplit_once(')')?
                .1
                .split_whitespace()
                .nth(19)?
                .parse()
                .ok()
        })
        .unwrap_or(0)
}

pub struct Guard<'a>(&'a File);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
struct Mapping {
    p: *mut c_void,
    len: usize,
}
impl Mapping {
    fn new(file: &File, offset: u64, len: usize, write: bool) -> io::Result<Self> {
        let p = unsafe {
            mmap(
                ptr::null_mut(),
                len,
                if write { 3 } else { 1 },
                1,
                file.as_raw_fd(),
                offset as i64,
            )
        };
        if p as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { p, len })
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe {
            munmap(self.p, self.len);
        }
    }
}
pub struct View {
    pub ptr: *mut u8,
    _data: Mapping,
    meta: Mapping,
    file: File,
    owner: Option<String>,
}
// 数据指针只在 Segment 的 gate 与文件锁保护下使用，说明里只有原子量会在公开后改动。
unsafe impl Send for View {}
unsafe impl Sync for View {}

/// 内核记着睡觉的线程，不需要登记。
pub struct Listener;
pub struct Wake(*const AtomicU32);
impl Wake {
    pub fn fire(self) {
        unsafe {
            syscall(
                FUTEX,
                self.0,
                FUTEX_WAKE,
                i32::MAX,
                ptr::null::<c_void>(),
                ptr::null::<c_void>(),
                0,
            )
        };
    }
}

fn open(path: &str, new: bool) -> io::Result<File> {
    // 只读的一方也用可写方式打开，因为它要能叫回自己的等待。数据仍按只读映射。
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(new)
        .mode(0o600)
        .custom_flags(0o400000) // O_NOFOLLOW
        .open(path)
}
impl View {
    pub fn connect(name: &str, size: Option<usize>, write: bool) -> io::Result<(Self, usize)> {
        let uid = unsafe { geteuid() };
        let path = format!(
            "/dev/shm/xmem2.{uid}.{}",
            name.strip_prefix("Local\\").unwrap()
        );
        let Some(n) = size else {
            let file = open(&path, false)?;
            let stat = file.metadata()?;
            let len = stat.len();
            if !stat.is_file() || stat.uid() != uid || len < 2 * UNIT || len % UNIT != 0 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let meta = Mapping::new(&file, len - UNIT, size_of::<Header>(), true)?;
            let n = unsafe { Header::capacity(meta.p.cast())? };
            if n as u64 > len - UNIT {
                return Err(io::ErrorKind::InvalidData.into());
            }
            return Self::map(file, meta, n, write);
        };
        // 先写好没有公开名字的文件，再一次挂上名字，别人不会打开到写了一半的共享区。
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let draft = format!(
            "/dev/shm/xmem2new.{uid}.{}.{}",
            std::process::id(),
            NEXT.fetch_add(1, Relaxed)
        );
        let end = (n as u64)
            .checked_next_multiple_of(UNIT)
            .filter(|n| *n <= i64::MAX as u64 - UNIT)
            .ok_or(io::ErrorKind::InvalidInput)?;
        let file = open(&draft, true)?;
        let made = (|| {
            file.set_len(end + UNIT)?;
            let meta = Mapping::new(&file, end, size_of::<Header>(), true)?;
            unsafe { Header::init(meta.p.cast(), n) }
            let made = Self::map(file, meta, n, write)?;
            std::fs::hard_link(&draft, &path)?;
            Ok(made)
        })();
        let _ = std::fs::remove_file(&draft);
        made.map(|(mut view, n)| {
            view.owner = Some(path);
            (view, n)
        })
    }
    fn map(file: File, meta: Mapping, n: usize, write: bool) -> io::Result<(Self, usize)> {
        let data = Mapping::new(&file, 0, n, write)?;
        Ok((
            Self {
                ptr: data.p.cast(),
                _data: data,
                meta,
                file,
                owner: None,
            },
            n,
        ))
    }
    fn header(&self) -> &Header {
        unsafe { &*self.meta.p.cast() }
    }
    pub fn lock(&self) -> io::Result<Guard<'_>> {
        self.file.lock()?;
        Ok(Guard(&self.file))
    }
    pub fn changes(&self) -> u32 {
        self.header().changes.load(SeqCst)
    }
    pub fn change(&self) -> Wake {
        let word = &self.header().changes;
        word.fetch_add(1, SeqCst);
        Wake(word)
    }
    pub fn listen(&self) -> io::Result<Listener> {
        Ok(Listener)
    }
    /// 计数已经不是 `seen` 时，内核不让它睡，立刻返回。
    pub fn sleep(&self, _: &Listener, seen: u32, limit: Duration) -> io::Result<()> {
        let limit = [limit.as_secs() as i64, limit.subsec_nanos() as i64];
        let status = unsafe {
            syscall(
                FUTEX,
                &self.header().changes as *const AtomicU32,
                FUTEX_WAIT,
                seen,
                limit.as_ptr(),
                ptr::null::<c_void>(),
                0,
            )
        };
        if status == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        match e.raw_os_error() {
            // EINTR、EAGAIN、ETIMEDOUT 都回去重新比较。
            Some(4 | 11 | 110) => Ok(()),
            _ => Err(e),
        }
    }
    /// 别的等待者会多醒一次，比较后继续睡。
    pub fn interrupt(&self) {
        self.change().fire()
    }
}
impl Drop for View {
    fn drop(&mut self) {
        if let Some(path) = &self.owner {
            self.header().closed.store(1, SeqCst);
            self.change().fire();
            let _ = std::fs::remove_file(path);
        }
    }
}
