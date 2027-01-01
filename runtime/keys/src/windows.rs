//! 凭据管理器的“普通凭据”：条目名是 `组/名字`，用户名是绑定的地址，内容按 UTF-16 存，
//! 和系统界面里手工修改时的写法相同。
use super::{Entry, Secret};
use std::{
    ptr::{null, null_mut},
    thread,
    time::Duration,
};
use zeroize::{Zeroize, Zeroizing};

const GENERIC: u32 = 1;
/// 留在这台电脑上，不随账户漫游。
const LOCAL_MACHINE: u32 = 2;
const NOT_FOUND: i32 = 1168;

#[repr(C)]
struct Credential {
    flags: u32,
    kind: u32,
    target: *mut u16,
    comment: *mut u16,
    written: [u32; 2],
    size: u32,
    blob: *mut u8,
    persist: u32,
    attributes: u32,
    attribute: *mut u8,
    alias: *mut u16,
    user: *mut u16,
}

#[link(name = "advapi32")]
extern "system" {
    fn CredWriteW(credential: *const Credential, flags: u32) -> i32;
    fn CredReadW(target: *const u16, kind: u32, flags: u32, out: *mut *mut Credential) -> i32;
    fn CredDeleteW(target: *const u16, kind: u32, flags: u32) -> i32;
    fn CredEnumerateW(
        filter: *const u16,
        flags: u32,
        count: *mut u32,
        out: *mut *mut *mut Credential,
    ) -> i32;
    fn CredFree(buffer: *mut u8);
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexExW(security: *const u8, name: *const u16, flags: u32, access: u32) -> *mut u8;
    fn WaitForSingleObject(handle: *mut u8, ms: u32) -> u32;
    fn ReleaseMutex(handle: *mut u8) -> i32;
    fn CloseHandle(handle: *mut u8) -> i32;
}

/// 每次存取都要排队。系统读一次凭据要先加载整份文件，约 20 毫秒，加载期间有人写的话，
/// 读完的旧内容会留作缓存：接下来的读都是旧的，接下来的写会把旧的写回去，刚存的就永久丢了。
/// 这些调用全都返回成功。
struct Turn(*mut u8);

impl Turn {
    fn wait() -> Result<Self, String> {
        const SYNCHRONIZE: u32 = 0x0010_0000;
        const ABANDONED: u32 = 0x80;
        // SAFETY: 名字以 0 结尾。失败时返回空。
        let handle =
            unsafe { CreateMutexExW(null(), wide("Local\\xloom-keys").as_ptr(), 0, SYNCHRONIZE) };
        if handle.is_null() {
            return Err(failed("lock"));
        }
        // SAFETY: 句柄有效。上一个持有者意外退出时也算等到了。
        match unsafe { WaitForSingleObject(handle, 30_000) } {
            0 | ABANDONED => Ok(Self(handle)),
            _ => {
                // SAFETY: 没有等到，只关闭句柄。
                unsafe { CloseHandle(handle) };
                Err("another program keeps changing the keys in Credential Manager; try again later".into())
            }
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: 由同一个线程取得，只归还和关闭一次。
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

/// 系统分配的一块，丢弃时归还。
struct Owned<T>(*mut T);
impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        // SAFETY: 指针来自成功的 CredReadW 或 CredEnumerateW，只归还一次。
        unsafe { CredFree(self.0.cast()) }
    }
}

pub(super) struct Store(String);

impl Store {
    pub(super) fn open(group: &str) -> Result<Self, String> {
        Ok(Self(group.into()))
    }
    fn target(&self, name: &str) -> Vec<u16> {
        wide(&format!("{}/{name}", self.0))
    }
    pub(super) fn set(&self, name: &str, to: &str, key: &str) -> Result<bool, String> {
        self.put(name, to, key, true)
    }
    pub(super) fn create(&self, name: &str, to: &str, key: &str) -> Result<(), String> {
        self.put(name, to, key, false).map(drop)
    }
    fn put(&self, name: &str, to: &str, key: &str, replace: bool) -> Result<bool, String> {
        let _turn = Turn::wait()?;
        let known = self.raw(name)?.is_some();
        if known && !replace {
            return Err("the candidate generation already exists".into());
        }
        let (mut target, mut user) = (self.target(name), wide(to));
        let mut blob: Zeroizing<Vec<u8>> =
            Zeroizing::new(key.encode_utf16().flat_map(u16::to_le_bytes).collect());
        let credential = Credential {
            flags: 0,
            kind: GENERIC,
            target: target.as_mut_ptr(),
            comment: null_mut(),
            written: [0; 2],
            size: blob.len() as u32,
            blob: blob.as_mut_ptr(),
            persist: LOCAL_MACHINE,
            attributes: 0,
            attribute: null_mut(),
            alias: null_mut(),
            user: user.as_mut_ptr(),
        };
        let write = || {
            // SAFETY: 各指针在调用期间有效，字符串以 0 结尾，长度和内容一致。
            match unsafe { CredWriteW(&credential, 0) } {
                0 => Err(failed("save")),
                _ => Ok(()),
            }
        };
        let saved = || {
            let now = self.get(name)?;
            Ok(now.is_some_and(|(k, t)| k.expose() == key && t == to))
        };
        settle(write, saved)?;
        Ok(known)
    }
    fn raw(&self, name: &str) -> Result<Option<Owned<Credential>>, String> {
        let _turn = Turn::wait()?;
        let mut out = null_mut();
        // SAFETY: 名字以 0 结尾，成功时系统写入一个有效指针。
        if unsafe { CredReadW(self.target(name).as_ptr(), GENERIC, 0, &mut out) } == 0 {
            return missing("read").map(|_| None);
        }
        Ok(Some(Owned(out)))
    }
    pub(super) fn get(&self, name: &str) -> Result<Option<(Secret, String)>, String> {
        let Some(owned) = self.raw(name)? else {
            return Ok(None);
        };
        self.decode(name, owned)
    }
    pub(super) fn vault_read(&self, name: &str) -> crate::vault::Result<(Secret, String)> {
        use crate::vault::Failure;
        let _turn = Turn::wait().map_err(|_| Failure::Unavailable)?;
        let mut out = null_mut();
        let target = self.target(name);
        // SAFETY: the terminated target lives across the call. Owned frees the result.
        if unsafe { CredReadW(target.as_ptr(), GENERIC, 0, &mut out) } == 0 {
            return Err(match std::io::Error::last_os_error().raw_os_error() {
                Some(NOT_FOUND) => Failure::Missing,
                Some(1312) => Failure::NoSession,
                Some(5) => Failure::Denied,
                _ => Failure::Unavailable,
            });
        }
        self.decode(name, Owned(out))
            .map_err(|_| Failure::Invalid)?
            .ok_or(Failure::Missing)
    }
    fn decode(
        &self,
        name: &str,
        owned: Owned<Credential>,
    ) -> Result<Option<(Secret, String)>, String> {
        // SAFETY: 归还以前结构和它指向的内容都有效。内容的长度由 size 给出。
        let (key, to) = unsafe {
            let c = &*owned.0;
            let blob = if c.size == 0 {
                &mut [][..]
            } else {
                std::slice::from_raw_parts_mut(c.blob, c.size as usize)
            };
            let units: Zeroizing<Vec<u16>> = Zeroizing::new(
                blob.chunks_exact(2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
                    .collect(),
            );
            blob.zeroize();
            (String::from_utf16(&units), text(c.user))
        };
        let key = key.map_err(|_| {
            format!(
                "cannot understand the content of credential {}/{name}",
                self.0
            )
        })?;
        Ok(Some((Secret::new(key), to)))
    }
    pub(super) fn list(&self) -> Result<Vec<Entry>, String> {
        let _turn = Turn::wait()?;
        let (mut count, mut out) = (0, null_mut());
        let filter = wide(&format!("{}/*", self.0));
        // SAFETY: 同上，成功时得到 count 个指针的数组。
        if unsafe { CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut out) } == 0 {
            return missing("list").map(|_| vec![]);
        }
        let owned = Owned(out);
        let prefix = format!("{}/", self.0);
        // SAFETY: 数组和各项在归还以前有效。
        let items = unsafe { std::slice::from_raw_parts(owned.0, count as usize) };
        let entry = |c: &*mut Credential| {
            // SAFETY: 同上。
            let c = unsafe { &**c };
            // SAFETY: 两个字符串以 0 结尾或者为空。
            let (target, to) = unsafe { (text(c.target), text(c.user)) };
            let name = target.strip_prefix(&prefix)?.to_owned();
            (c.kind == GENERIC && super::check_name(&name).is_ok()).then_some(Entry { name, to })
        };
        Ok(items.iter().filter_map(entry).collect())
    }
    pub(super) fn remove(&self, name: &str) -> Result<bool, String> {
        let _turn = Turn::wait()?;
        if self.raw(name)?.is_none() {
            return Ok(false);
        }
        let delete = || {
            // SAFETY: 名字以 0 结尾。
            match unsafe { CredDeleteW(self.target(name).as_ptr(), GENERIC, 0) } {
                0 => missing("delete"),
                _ => Ok(()),
            }
        };
        settle(delete, || Ok(self.raw(name)?.is_none()))?;
        Ok(true)
    }
}

/// 别的程序不和我们排队，它们正好在读的时候，写进去的也会被盖掉。
/// 等它们加载完再核对，连着两次都对才算，没有写进去就重来。
fn settle(
    act: impl Fn() -> Result<(), String>,
    done: impl Fn() -> Result<bool, String>,
) -> Result<(), String> {
    for _ in 0..5 {
        act()?;
        let mut good = 0;
        for _ in 0..4 {
            thread::sleep(Duration::from_millis(40));
            good = if done()? { good + 1 } else { 0 };
            if good == 2 {
                return Ok(());
            }
        }
    }
    Err("another program keeps changing Credential Manager, so nothing was changed; try again later".into())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// # Safety
/// `p` 为空，或者指向以 0 结尾的字符串。
unsafe fn text(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let len = (0..).take_while(|&i| *p.add(i) != 0).count();
    String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
}

fn missing(what: &str) -> Result<(), String> {
    match std::io::Error::last_os_error().raw_os_error() {
        Some(NOT_FOUND) => Ok(()),
        _ => Err(failed(what)),
    }
}

fn failed(what: &str) -> String {
    let e = std::io::Error::last_os_error();
    format!("cannot {what} keys in Credential Manager: {e}")
}
