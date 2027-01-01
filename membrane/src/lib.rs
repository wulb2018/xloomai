//! 命名共享数据区。所有 SDK 使用相同的锁和容量检查，偏移 0 是数据的第一个字节。
//! C ABI 在 `runtime/membrane-abi`，单独成一个动态库。
#[cfg(windows)]
#[path = "windows.rs"]
mod os;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod os;
use std::{
    io,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

const MAGIC: [u8; 8] = *b"XMEM0002";
/// 通知可能丢在“写完、还没通知就崩溃”的写入方手里，所以睡着的等待每秒重新比较一次。
const RECHECK: Duration = Duration::from_secs(1);
/// 重新创建时，等别的程序放开上一个创建者留下的共享区。它们最多一秒发现创建者已经不在。
const RELEASE: Duration = Duration::from_secs(3);

/// 共享区的说明，与数据分开映射。`magic` 最后写，读到它就说明其余内容已经齐全。
#[repr(C)]
struct Header {
    magic: [u8; 8],
    size: u64,
    /// 每次写入或通知加一。Linux 的等待者睡在它上面。
    changes: AtomicU32,
    /// 创建者正常关闭后为 1。
    closed: AtomicU32,
    /// 创建者的进程号和进程启动时刻，两者一起才能认准进程。
    owner: AtomicU32,
    _pad: u32,
    born: AtomicU64,
    /// Windows 上每一位对应一个等待者的具名事件。
    listeners: AtomicU64,
    _reserved: [u64; 2],
}
const _: () = assert!(size_of::<Header>() == 64);

impl Header {
    /// 在新建、清零、还没有公开的说明上调用。
    unsafe fn init(this: *mut Header, size: usize) {
        (*this).size = size as u64;
        (*this).owner = AtomicU32::new(std::process::id());
        (*this).born = AtomicU64::new(os::process_born());
        (*this).magic = MAGIC;
    }
    unsafe fn capacity(this: *const Header) -> io::Result<usize> {
        if (*this).magic != MAGIC {
            return Err(io::Error::other(
                "the layout description does not match; the creator may use another version of x_membrane",
            ));
        }
        match (*this).size {
            0 => Err(io::ErrorKind::InvalidData.into()),
            n if n > isize::MAX as u64 => Err(io::ErrorKind::InvalidData.into()),
            n => Ok(n as usize),
        }
    }
    /// 创建者已经关闭，或者它的进程已经结束。
    fn abandoned(&self) -> bool {
        self.closed.load(SeqCst) != 0
            || !os::process_alive(self.owner.load(SeqCst), self.born.load(SeqCst))
    }
}

/// 本进程持有的视图。一个 Segment 的多线程访问还要串行化，
/// 因为 Linux 的文件锁对同一个打开的文件描述符不会互斥。等待者睡觉时不占用 gate。
pub struct Segment {
    gate: Mutex<()>,
    view: os::View,
    stopped: AtomicBool,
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
        || base.starts_with("xloom.wake.")
    {
        return Err("invalid shared region name; use a local name or Local\\name".into());
    }
    Ok(format!("Local\\{base}"))
}
impl Segment {
    /// 新建且清零，同名对象已存在时失败。
    pub fn create(name: &str, size: usize) -> Result<Self, String> {
        if size == 0 || size > isize::MAX as usize {
            return Err("invalid shared region size".into());
        }
        let name = canonical_name(name)?;
        let end = Instant::now() + RELEASE;
        loop {
            match os::View::create(&name, size) {
                Ok(view) => return Ok(Self::new(view, size, true)),
                Err(e)
                    if e.kind() == io::ErrorKind::AlreadyExists
                        && Instant::now() < end
                        && os::View::leftover(&name) =>
                {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(e) => return Err(format!("cannot create shared region {name}: {e}")),
            }
        }
    }
    /// 只打开已经存在的共享区，不创建或调整容量。
    pub fn open(name: &str, writable: bool) -> Result<Self, String> {
        let name = canonical_name(name)?;
        let (view, size) = os::View::open(&name, writable, false)
            .map_err(|e| format!("cannot open shared region {name}: {e}"))?;
        Ok(Self::new(view, size, writable))
    }
    /// 创建者还在时才打开。`None` 表示还没有创建，或者创建者已经离开。
    pub fn open_live(name: &str, writable: bool) -> Result<Option<Self>, String> {
        let name = canonical_name(name)?;
        match os::View::open(&name, writable, true) {
            Ok((view, size)) => Ok(Some(Self::new(view, size, writable))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("cannot open shared region {name}: {e}")),
        }
    }
    fn new(view: os::View, size: usize, writable: bool) -> Self {
        Self {
            gate: Mutex::new(()),
            view,
            stopped: AtomicBool::new(false),
            size,
            writable,
        }
    }
    /// 创建者已经关闭，或者它的进程已经结束。要查进程，不适合频繁调用。
    pub fn abandoned(&self) -> bool {
        self.view.header().abandoned()
    }
    /// 创建者正常关闭过。只读一个标志。
    pub fn closed(&self) -> bool {
        self.view.header().closed.load(SeqCst) != 0
    }
    /// 看着整块共享区，不管变的是哪个字段。
    pub fn watch(self: &Arc<Self>) -> Result<Watch, String> {
        let listener = self
            .locked(|| (self.view.listen(), None))?
            .map_err(|e| format!("cannot wait on the shared region: {e}"))?;
        Ok(Watch {
            segment: self.clone(),
            listener,
        })
    }
    /// 到目前为止的变更次数，会回绕，只用来比较是否相同。
    pub fn changes(&self) -> u32 {
        self.view.changes()
    }
    pub fn size(&self) -> usize {
        self.size
    }
    pub fn check_range(&self, offset: usize, len: usize) -> Result<(), String> {
        if offset > self.size || len > self.size - offset {
            return Err(format!(
                "shared region access out of bounds: offset {offset}, width {len}, size {}",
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
            return Err("cannot write to a read-only shared region".into());
        }
        self.check_range(offset, len)?;
        self.locked(|| {
            let out = body(unsafe { self.view.ptr.add(offset) });
            (out, write.then(|| self.view.change()))
        })
    }
    /// 登记和清理等待者都在区锁里做，叫醒放在锁外，免得醒来的一方立刻又被锁挡住。
    fn locked<T>(&self, body: impl FnOnce() -> (T, Option<os::Wake>)) -> Result<T, String> {
        let gate = self
            .gate
            .lock()
            .map_err(|_| "the local lock of the shared region is broken")?;
        let guard = self
            .view
            .lock()
            .map_err(|e| format!("cannot lock the shared region: {e}"))?;
        let (out, wake) = body();
        drop(guard);
        drop(gate);
        if let Some(wake) = wake {
            wake.fire()
        }
        Ok(out)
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
            return Err("the compare width does not match".into());
        }
        self.check_range(offset, src.len())?;
        let mut before = vec![0; src.len()];
        self.access(offset, src.len(), true, |p| unsafe {
            transfer(p, src.len(), Some(&mut before), Some(src), expected)
        })?;
        Ok(before)
    }
    /// 直接写映射、不经过 `write` 的程序，写完后调用一次。
    pub fn notify(&self) -> Result<(), String> {
        if !self.writable {
            return Err("a read-only shared region cannot notify".into());
        }
        self.locked(|| ((), Some(self.view.change())))
    }
    /// 等 `offset` 处的字节变得和 `old` 不同。`true` 变了，`false` 超时。`None` 表示不限时。
    ///
    /// 开始时已经不同就立刻返回，所以先读再等不会漏掉中间的写入。连续几次写入可能只醒一次。
    pub fn wait(
        &self,
        offset: usize,
        old: &[u8],
        timeout: Option<Duration>,
    ) -> Result<bool, String> {
        self.check_range(offset, old.len())?;
        if old.is_empty() {
            return Err("the number of bytes to wait on cannot be 0".into());
        }
        let end = timeout.and_then(|t| Instant::now().checked_add(t));
        let mut now = vec![0; old.len()];
        let mut listener = None;
        loop {
            let seen = self.view.changes();
            if self.stopped.load(SeqCst) {
                return Err("the wait was cancelled".into());
            }
            self.read(offset, &mut now)?;
            if now != old {
                return Ok(true);
            }
            let left = end.map_or(RECHECK, |t| t.saturating_duration_since(Instant::now()));
            if left.is_zero() {
                return Ok(false);
            }
            match &listener {
                Some(l) => self
                    .view
                    .sleep(l, seen, left.min(RECHECK))
                    .map_err(|e| format!("cannot wait on the shared region: {e}"))?,
                // 登记之后再比较一次，登记之前的写入由这次比较看到，之后的会叫醒。
                None => {
                    listener = Some(
                        self.locked(|| (self.view.listen(), None))?
                            .map_err(|e| format!("cannot wait on the shared region: {e}"))?,
                    )
                }
            }
        }
    }
    /// 结束这个句柄上正在进行和以后的等待，读写不受影响。关闭句柄前用它叫回等待的线程。
    pub fn cancel_waits(&self) {
        self.stopped.store(true, SeqCst);
        self.view.interrupt();
    }
}

/// 一次登记，反复等。登记之后的变化不会漏掉。
pub struct Watch {
    segment: Arc<Segment>,
    listener: os::Listener,
}
impl Watch {
    /// 等变更次数不再是 `seen`、句柄取消等待或者超时。返回后由调用方重新比较。
    pub fn wait(&self, seen: u32, limit: Duration) -> Result<(), String> {
        let s = &self.segment;
        if s.stopped.load(SeqCst) || s.view.changes() != seen {
            return Ok(());
        }
        s.view
            .sleep(&self.listener, seen, limit)
            .map_err(|e| format!("cannot wait on the shared region: {e}"))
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
