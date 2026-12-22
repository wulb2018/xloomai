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

/// 进程的状态字母和启动时刻，后者是从开机算起的时钟滴答。
fn stat(pid: impl std::fmt::Display) -> io::Result<Option<(u8, u64)>> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    // 第二项是带括号的程序名，里面可能有空格，所以从最后一个括号后面数。
    Ok(s.rsplit_once(')').and_then(|(_, rest)| {
        let mut items = rest.split_whitespace();
        let state = *items.next()?.as_bytes().first()?;
        Some((state, items.nth(18)?.parse().ok()?))
    }))
}
pub fn process_born() -> u64 {
    stat("self").ok().flatten().map_or(0, |(_, born)| born)
}
/// 进程号会被系统重用，所以还要核对启动时刻。查不出来时当作还在。
/// 已经结束、父进程还没回收的进程不算在。
pub fn process_alive(pid: u32, born: u64) -> bool {
    match stat(pid) {
        Ok(Some((state, start))) => !matches!(state, b'Z' | b'X') && (born == 0 || start == born),
        Ok(None) => true,
        // 读到一半时进程结束，内核返回 ESRCH。
        Err(e) => e.kind() != io::ErrorKind::NotFound && e.raw_os_error() != Some(3),
    }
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
fn path(name: &str) -> String {
    let name = name.strip_prefix("Local\\").unwrap();
    format!("/dev/shm/xmem2.{}.{name}", unsafe { geteuid() })
}
/// 打开已经公开的文件，返回说明和容量。
fn published(path: &str) -> io::Result<(File, Mapping, usize)> {
    let file = open(path, false)?;
    let stat = file.metadata()?;
    let len = stat.len();
    if !stat.is_file() || stat.uid() != unsafe { geteuid() } || len < 2 * UNIT || len % UNIT != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let meta = Mapping::new(&file, len - UNIT, size_of::<Header>(), true)?;
    let n = unsafe { Header::capacity(meta.p.cast())? };
    if n as u64 > len - UNIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((file, meta, n))
}
impl View {
    /// `live` 要求创建者还在，否则当作不存在。
    pub fn open(name: &str, write: bool, live: bool) -> io::Result<(Self, usize)> {
        let (file, meta, n) = published(&path(name))?;
        if live && unsafe { (*meta.p.cast::<Header>()).abandoned() } {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok((Self::map(file, meta, n, write)?, n))
    }
    /// 创建者崩溃时来不及取消名字，由下一个创建者清掉。返回是否值得再创建一次。
    pub fn leftover(name: &str) -> bool {
        let path = path(name);
        let (file, meta, _) = match published(&path) {
            Ok(v) => v,
            Err(e) => return e.kind() == io::ErrorKind::NotFound,
        };
        if !unsafe { (*meta.p.cast::<Header>()).abandoned() } || file.lock().is_err() {
            return false;
        }
        let _guard = Guard(&file);
        // 锁住以后再核对名字，免得删掉别人刚刚重新创建的那一份。
        let same = file.metadata().and_then(|a| {
            let b = std::fs::symlink_metadata(&path)?;
            Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
        });
        !matches!(same, Ok(true)) || std::fs::remove_file(&path).is_ok()
    }
    pub fn create(name: &str, n: usize) -> io::Result<Self> {
        let uid = unsafe { geteuid() };
        let path = path(name);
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
            let made = Self::map(file, meta, n, true)?;
            std::fs::hard_link(&draft, &path)?;
            Ok(made)
        })();
        let _ = std::fs::remove_file(&draft);
        made.map(|mut view| {
            view.owner = Some(path);
            view
        })
    }
    fn map(file: File, meta: Mapping, n: usize, write: bool) -> io::Result<Self> {
        let data = Mapping::new(&file, 0, n, write)?;
        Ok(Self {
            ptr: data.p.cast(),
            _data: data,
            meta,
            file,
            owner: None,
        })
    }
    pub fn header(&self) -> &Header {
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
            // 先取消名字。标记关闭以后别人就可能重新创建，再删会删掉新的那一份。
            let _ = std::fs::remove_file(path);
            self.header().closed.store(1, SeqCst);
            self.change().fire();
        }
    }
}
