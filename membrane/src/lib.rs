//! 命名共享数据区。所有 SDK 使用相同的锁和容量检查，偏移 0 是数据的第一个字节。
mod ffi;
#[cfg(windows)]
#[path = "windows.rs"]
mod os;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod os;
use std::sync::Mutex;

/// 本进程持有的视图。一个 Segment 的多线程访问还要串行化，
/// 因为 Linux 的文件锁对同一个打开的文件描述符不会互斥。
pub struct Segment {
    view: Mutex<os::View>,
    size: usize,
    writable: bool,
}
pub fn canonical_name(name: &str) -> Result<String, String> {
    let base = name.strip_prefix("Local\\").unwrap_or(name);
    if base.is_empty()
        || base.len() > 200
        || base.contains(['\\', '/', '\0'])
        || base.starts_with("xloom.meta.")
        || base.starts_with("xloom.lock.")
    {
        return Err("共享区名称无效，使用本地名字或 Local\\名字".into());
    }
    Ok(format!("Local\\{base}"))
}
impl Segment {
    /// 新建且清零，同名对象已存在时失败。
    pub fn create(name: &str, size: usize) -> Result<Self, String> {
        if size == 0 || size > isize::MAX as usize {
            return Err("共享区容量无效".into());
        }
        Self::connect(name, Some(size), true)
    }
    /// 只打开已经存在的共享区，不创建或调整容量。
    pub fn open(name: &str, writable: bool) -> Result<Self, String> {
        Self::connect(name, None, writable)
    }
    fn connect(name: &str, size: Option<usize>, writable: bool) -> Result<Self, String> {
        let name = canonical_name(name)?;
        let (view, size) = os::View::connect(&name, size, writable)
            .map_err(|e| format!("共享区 {name} 打开失败，{e}"))?;
        Ok(Self {
            view: Mutex::new(view),
            size,
            writable,
        })
    }
    pub fn size(&self) -> usize {
        self.size
    }
    pub fn check_range(&self, offset: usize, len: usize) -> Result<(), String> {
        if offset > self.size || len > self.size - offset {
            return Err(format!(
                "共享区越界，偏移 {offset}，宽度 {len}，容量 {}",
                self.size
            ));
        }
        Ok(())
    }
    fn access<T>(
        &self,
        offset: usize,
        len: usize,
        write: bool,
        body: impl FnOnce(*mut u8) -> T,
    ) -> Result<T, String> {
        if write && !self.writable {
            return Err("只读共享区不能写入".into());
        }
        self.check_range(offset, len)?;
        let view = self.view.lock().map_err(|_| "共享区本地锁异常")?;
        let _guard = view.lock().map_err(|e| format!("共享区加锁失败，{e}"))?;
        Ok(body(unsafe { view.ptr.add(offset) }))
    }
    pub fn read(&self, offset: usize, dst: &mut [u8]) -> Result<(), String> {
        self.access(offset, dst.len(), false, |p| unsafe {
            transfer(p, dst.len(), Some(dst), None, None)
        })
    }
    pub fn write(&self, offset: usize, src: &[u8]) -> Result<(), String> {
        self.access(offset, src.len(), true, |p| unsafe {
            transfer(p, src.len(), None, Some(src), None)
        })
    }
    /// 返回交换前的原始字节。仅当它们与 expected 一致时才执行有条件的写入。
    pub fn replace(
        &self,
        offset: usize,
        src: &[u8],
        expected: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        if expected.is_some_and(|v| v.len() != src.len()) {
            return Err("比较宽度不符".into());
        }
        self.check_range(offset, src.len())?;
        let mut before = vec![0; src.len()];
        self.access(offset, src.len(), true, |p| unsafe {
            transfer(p, src.len(), Some(&mut before), Some(src), expected)
        })?;
        Ok(before)
    }
}

// 调用者已校验映射、长度、写权限并持有区锁。对齐的标量用同宽原子操作，
// 记录和不对齐的 SDK 字节缓冲在区锁内复制。比较和恢复共用一次临界区。
unsafe fn transfer(
    p: *mut u8,
    len: usize,
    mut out: Option<&mut [u8]>,
    src: Option<&[u8]>,
    expected: Option<&[u8]>,
) {
    use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, AtomicU8, Ordering::SeqCst};
    macro_rules! scalar {
        ($atomic:ty,$ty:ty) => {{
            let cell = &*p.cast::<$atomic>();
            let old = if let Some(bytes) = src {
                let value = <$ty>::from_ne_bytes(bytes.try_into().unwrap());
                if let Some(expect) = expected {
                    let prev = <$ty>::from_ne_bytes(expect.try_into().unwrap());
                    cell.compare_exchange(prev, value, SeqCst, SeqCst)
                        .unwrap_or_else(|v| v)
                } else if out.is_some() {
                    cell.swap(value, SeqCst)
                } else {
                    cell.store(value, SeqCst);
                    return;
                }
            } else {
                cell.load(SeqCst)
            };
            if let Some(dst) = out {
                dst.copy_from_slice(&old.to_ne_bytes())
            }
            return;
        }};
    }
    match len {
        1 => scalar!(AtomicU8, u8),
        2 if p.cast::<AtomicU16>().is_aligned() => scalar!(AtomicU16, u16),
        4 if p.cast::<AtomicU32>().is_aligned() => scalar!(AtomicU32, u32),
        8 if p.cast::<AtomicU64>().is_aligned() => scalar!(AtomicU64, u64),
        _ => {}
    }
    if let Some(dst) = out.as_deref_mut() {
        std::ptr::copy_nonoverlapping(p, dst.as_mut_ptr(), len)
    }
    if let Some(bytes) = src {
        if expected.is_none() || expected == out.as_deref() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, len)
        }
    }
}
