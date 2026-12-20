use std::{ffi::c_void, io, ptr};
type Raw = *mut c_void;
const READ: u32 = 4;
const WRITE: u32 = 2;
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
                Err(io::Error::other("共享区上次写入异常中断"))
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
                if code == 183 {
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
    _meta: Mapping,
    mutex: Handle,
}
// 数据指针只在本地 Mutex 与命名互斥量保护下使用，视图和句柄同寿命。
unsafe impl Send for View {}
impl View {
    pub fn connect(name: &str, size: Option<usize>, write: bool) -> io::Result<(Self, usize)> {
        let key = name.strip_prefix("Local\\").unwrap();
        let mutex = Handle::checked(unsafe {
            CreateMutexW(
                ptr::null_mut(),
                0,
                wide(&format!("Local\\xloom.lock.{key}")).as_ptr(),
            )
        })?;
        let guard = mutex.lock()?;
        let create = size.is_some();
        // Windows 把映射向上取整到页。以单独的 16 字节说明保留原容量，字段偏移不变。
        let meta = Mapping::new(&format!("Local\\xloom.meta.{key}"), create, 16, create)?;
        let mut bytes = [0u8; 16];
        let n = if let Some(n) = size {
            n
        } else {
            unsafe { ptr::copy_nonoverlapping(meta.p.cast(), bytes.as_mut_ptr(), 16) }
            if &bytes[..8] != b"XMEM0001" {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let n = u64::from_le_bytes(bytes[8..].try_into().unwrap());
            if n == 0 || n > isize::MAX as u64 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            n as usize
        };
        let data = Mapping::new(name, create, n, write)?;
        if create {
            bytes[..8].copy_from_slice(b"XMEM0001");
            bytes[8..].copy_from_slice(&(n as u64).to_le_bytes());
            unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), meta.p.cast(), 16) }
        }
        drop(guard);
        Ok((
            Self {
                ptr: data.p.cast(),
                _data: data,
                _meta: meta,
                mutex,
            },
            n,
        ))
    }
    pub fn lock(&self) -> io::Result<Guard<'_>> {
        self.mutex.lock()
    }
}
