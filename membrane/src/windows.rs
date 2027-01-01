use crate::Header;
use std::{ffi::c_void, io, ptr, sync::atomic::Ordering::SeqCst, time::Duration};
type Raw = *mut c_void;
const READ: u32 = 4;
const WRITE: u32 = 2;
const EXISTS: u32 = 183;
const EVENT_MODIFY: u32 = 2;
#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(sa: Raw, owner: i32, name: *const u16) -> Raw;
    fn WaitForSingleObject(handle: Raw, ms: u32) -> u32;
    fn ReleaseMutex(handle: Raw) -> i32;
    fn CreateFileMappingW(
        file: Raw,
        sa: Raw,
        protect: u32,
        high: u32,
        low: u32,
        name: *const u16,
    ) -> Raw;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Raw;
    fn MapViewOfFile(handle: Raw, access: u32, high: u32, low: u32, n: usize) -> Raw;
    fn UnmapViewOfFile(p: Raw) -> i32;
    fn CloseHandle(h: Raw) -> i32;
    fn GetLastError() -> u32;
    fn CreateEventW(sa: Raw, manual: i32, initial: i32, name: *const u16) -> Raw;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> Raw;
    fn SetEvent(h: Raw) -> i32;
    fn WaitForMultipleObjects(n: u32, handles: *const Raw, all: i32, ms: u32) -> u32;
    fn GetCurrentProcess() -> Raw;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Raw;
    fn GetProcessTimes(
        process: Raw,
        born: *mut u64,
        exit: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
}
pub fn process_born() -> u64 {
    let mut t = [0u64; 4];
    let [born, exit, kernel, user] = &mut t;
    unsafe { GetProcessTimes(GetCurrentProcess(), born, exit, kernel, user) };
    t[0]
}
/// 进程号会被系统重用，所以还要核对启动时刻。查不出来时当作还在。
pub fn process_alive(pid: u32, born: u64) -> bool {
    const QUERY: u32 = 0x1000;
    const SYNCHRONIZE: u32 = 0x10_0000;
    const NO_SUCH: i32 = 87;
    let h = match Handle::checked(unsafe { OpenProcess(QUERY | SYNCHRONIZE, 0, pid) }) {
        Ok(h) => h,
        Err(e) => return e.raw_os_error() != Some(NO_SUCH),
    };
    let mut t = [0u64; 4];
    let [start, exit, kernel, user] = &mut t;
    let known = unsafe { GetProcessTimes(h.0, start, exit, kernel, user) } != 0;
    if known && born != 0 && t[0] != born {
        return false;
    }
    // 进程结束后句柄变成有信号。
    (unsafe { WaitForSingleObject(h.0, 0) }) != 0
}
fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}
struct Handle(Raw);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
impl Handle {
    fn checked(h: Raw) -> io::Result<Self> {
        if h.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(h))
        }
    }
    fn lock(&self) -> io::Result<Guard<'_>> {
        match unsafe { WaitForSingleObject(self.0, 5000) } {
            0 => Ok(Guard(self)),
            0x80 => {
                drop(Guard(self));
                Err(io::Error::other(
                    "the last write to the shared region was interrupted",
                ))
            }
            258 => Err(io::ErrorKind::TimedOut.into()),
            _ => Err(io::Error::last_os_error()),
        }
    }
}
pub struct Guard<'a>(&'a Handle);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0 .0);
        }
    }
}

struct Mapping {
    p: Raw,
    _handle: Handle,
}
impl Mapping {
    fn new(name: &str, create: bool, size: usize, write: bool) -> io::Result<Self> {
        let key = wide(name);
        let access = if write { READ | WRITE } else { READ };
        let h = unsafe {
            if create {
                let raw = CreateFileMappingW(
                    -1isize as Raw,
                    ptr::null_mut(),
                    4,
                    ((size as u64) >> 32) as u32,
                    size as u32,
                    key.as_ptr(),
                );
                let code = GetLastError();
                if raw.is_null() {
                    return Err(io::Error::from_raw_os_error(code as i32));
                }
                let h = Handle(raw);
                if code == EXISTS {
                    return Err(io::ErrorKind::AlreadyExists.into());
                }
                h
            } else {
                Handle::checked(OpenFileMappingW(access, 0, key.as_ptr()))?
            }
        };
        let p = unsafe { MapViewOfFile(h.0, access, 0, 0, size) };
        if p.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { p, _handle: h })
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.p);
        }
    }
}

pub struct View {
    pub ptr: *mut u8,
    _data: Mapping,
    meta: Mapping,
    mutex: Handle,
    /// 手动复位，置位后这个句柄上的等待都立刻返回。
    stop: Handle,
    key: String,
    owner: bool,
}
// 数据指针只在 Segment 的 gate 与命名互斥量保护下使用，说明里只有原子量会在公开后改动。
unsafe impl Send for View {}
unsafe impl Sync for View {}

/// 一个等待者占一个具名的自动复位事件。事件会记住置位，比较和睡觉之间的写入不会漏掉。
/// 进程崩溃时系统回收名字，写入方打不开就清掉登记，所以这里不用注销。
pub struct Listener(Handle);
/// 已经在区锁里打开的事件，出锁后置位。
pub struct Wake(Vec<Handle>);
impl Wake {
    pub fn fire(self) {
        for h in self.0 {
            unsafe { SetEvent(h.0) };
        }
    }
}

impl View {
    pub fn create(name: &str, size: usize) -> io::Result<Self> {
        Self::connect(name, Some(size), true, false).map(|(view, _)| view)
    }
    /// `live` 要求创建者还在，否则当作不存在。
    pub fn open(name: &str, write: bool, live: bool) -> io::Result<(Self, usize)> {
        Self::connect(name, None, write, live)
    }
    /// 名字还被别的程序占着，但创建者已经离开。
    pub fn leftover(name: &str) -> bool {
        matches!(Self::open(name, false, true), Err(e) if e.kind() == io::ErrorKind::NotFound)
    }
    fn connect(
        name: &str,
        size: Option<usize>,
        write: bool,
        live: bool,
    ) -> io::Result<(Self, usize)> {
        let key = name.strip_prefix("Local\\").unwrap();
        let mutex = Handle::checked(unsafe {
            CreateMutexW(
                ptr::null_mut(),
                0,
                wide(&format!("Local\\xloom.lock.{key}")).as_ptr(),
            )
        })?;
        let stop = Handle::checked(unsafe { CreateEventW(ptr::null_mut(), 1, 0, ptr::null()) })?;
        let guard = mutex.lock()?;
        let create = size.is_some();
        // Windows 把映射向上取整到页。说明单独映射并保留原容量，字段偏移不变。
        // 只读的一方也要登记等待，所以说明总是可写。
        let meta = Mapping::new(
            &format!("Local\\xloom.meta.{key}"),
            create,
            size_of::<Header>(),
            true,
        )?;
        let header = meta.p.cast::<Header>();
        let n = match size {
            Some(n) => n,
            None => unsafe {
                let n = Header::capacity(header)?;
                // 在区锁里放掉句柄，免得挡住正要重新创建的一方。
                if live && (*header).abandoned() {
                    return Err(io::ErrorKind::NotFound.into());
                }
                n
            },
        };
        let data = Mapping::new(name, create, n, write)?;
        if create {
            unsafe { Header::init(header, n) }
        }
        drop(guard);
        Ok((
            Self {
                ptr: data.p.cast(),
                _data: data,
                meta,
                mutex,
                stop,
                key: key.into(),
                owner: create,
            },
            n,
        ))
    }
    pub fn lock(&self) -> io::Result<Guard<'_>> {
        self.mutex.lock()
    }
    pub fn header(&self) -> &Header {
        unsafe { &*self.meta.p.cast() }
    }
    fn slot(&self, i: u32) -> Vec<u16> {
        wide(&format!("Local\\xloom.wake.{}.{i}", self.key))
    }
    pub fn changes(&self) -> u32 {
        self.header().changes.load(SeqCst)
    }
    /// 记一次变更，打开要叫醒的事件。调用者持有区锁，登记不会同时进行，可以清掉死去的等待者。
    pub fn change(&self) -> Wake {
        let h = self.header();
        h.changes.fetch_add(1, SeqCst);
        let (wake, dead) = self.wakeable(h.listeners.load(SeqCst));
        if dead != 0 {
            h.listeners.fetch_and(!dead, SeqCst);
        }
        wake
    }
    fn wakeable(&self, mut mask: u64) -> (Wake, u64) {
        let (mut live, mut dead) = (vec![], 0);
        while mask != 0 {
            let i = mask.trailing_zeros();
            mask &= mask - 1;
            let h = unsafe { OpenEventW(EVENT_MODIFY, 0, self.slot(i).as_ptr()) };
            if h.is_null() {
                dead |= 1 << i
            } else {
                live.push(Handle(h))
            }
        }
        (Wake(live), dead)
    }
    /// 调用者持有区锁。名字还被别人占着就换下一个。
    pub fn listen(&self) -> io::Result<Listener> {
        for i in 0..64 {
            let (raw, code) = unsafe {
                let raw = CreateEventW(ptr::null_mut(), 0, 0, self.slot(i).as_ptr());
                (raw, GetLastError())
            };
            if raw.is_null() {
                continue;
            }
            let event = Handle(raw);
            if code != EXISTS {
                self.header().listeners.fetch_or(1 << i, SeqCst);
                return Ok(Listener(event));
            }
        }
        Err(io::Error::other(
            "one shared region can have at most 64 waits at the same time",
        ))
    }
    pub fn sleep(&self, listener: &Listener, _seen: u32, limit: Duration) -> io::Result<()> {
        let handles = [listener.0 .0, self.stop.0];
        let ms = limit.as_millis().max(1) as u32;
        match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, ms) } {
            0 | 1 | 258 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }
    pub fn interrupt(&self) {
        unsafe { SetEvent(self.stop.0) };
    }
}
impl Drop for View {
    fn drop(&mut self) {
        if self.owner {
            let h = self.header();
            h.closed.store(1, SeqCst);
            h.changes.fetch_add(1, SeqCst);
            // 不加锁，免得关闭时被别人挡住，所以只叫醒，不清理登记。
            self.wakeable(h.listeners.load(SeqCst)).0.fire()
        }
    }
}
