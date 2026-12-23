//! 机器码使用的地址必须稳定。每块分别分配，在所属主人的最后一个引用释放时回收。
use super::*;
use std::alloc::{alloc_zeroed, dealloc, Layout};
use x_execution::Reader;

pub(super) struct Block {
    addr: usize,
    layout: Layout,
    live: Arc<AtomicUsize>,
}
impl Drop for Block {
    fn drop(&mut self) {
        unsafe {
            // 开发版里把放掉的内存涂花：还有人在读的话，马上看得出来。
            if cfg!(debug_assertions) {
                (self.addr as *mut u8).write_bytes(0xDD, self.layout.size())
            }
            dealloc(self.addr as *mut u8, self.layout)
        }
        self.live.fetch_sub(self.layout.size(), Ordering::Relaxed);
    }
}

pub(super) struct Heap {
    pub live: Arc<AtomicUsize>,
    blocks: Mutex<BTreeMap<usize, Block>>,
    pub(super) generations: x_execution::Generations<Block>,
}
impl Heap {
    pub fn new(live: Arc<AtomicUsize>) -> Arc<Self> {
        Arc::new(Self {
            live,
            blocks: Mutex::default(),
            generations: Default::default(),
        })
    }
    pub fn alloc(&self, size: usize, align: usize) -> Result<usize, String> {
        let layout = Layout::from_size_align(size.max(1), align).map_err(|_| "分配布局无效")?;
        let addr = unsafe { alloc_zeroed(layout) } as usize;
        if addr == 0 {
            return Err("线内存不足".into());
        }
        self.live.fetch_add(layout.size(), Ordering::Relaxed);
        self.blocks.lock().unwrap().insert(
            addr,
            Block {
                addr,
                layout,
                live: self.live.clone(),
            },
        );
        Ok(addr)
    }
    /// 一次激活开始。它在的时候，换下来的内存先不回收。
    pub(super) fn enter(&self) -> Reader<Block> {
        self.generations.enter()
    }
    pub fn free(&self, addr: usize) -> Result<(), String> {
        if addr != 0 {
            let old = self
                .blocks
                .lock()
                .unwrap()
                .remove(&addr)
                .ok_or("释放的值不属于该主人")?;
            self.generations.retire(old);
        }
        Ok(())
    }
    /// `p` 是不是指在这个主人名下的某一块里。
    fn holds(&self, p: usize) -> bool {
        let blocks = self.blocks.lock().unwrap();
        let block = blocks.range(..=p).next_back().map(|b| b.1);
        block.is_some_and(|b| p - b.addr < b.layout.size())
    }
    pub fn string(&self, s: String) -> Result<(u64, u64), String> {
        let p = self.alloc(s.len(), 1)?;
        unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), p as *mut u8, s.len()) };
        Ok((p as u64, s.len() as u64))
    }
    /// 一个 `List[String]`，返回表头。
    pub fn strings(&self, all: Vec<String>) -> Result<u64, String> {
        let len = all.len();
        let data = self.alloc(16 * len, 8)?;
        for (i, s) in all.into_iter().enumerate() {
            let (p, n) = self.string(s)?;
            unsafe { ((data + 16 * i) as *mut [u64; 2]).write([p, n]) };
        }
        let head = self.alloc(24, 8)?;
        unsafe { (head as *mut [u64; 3]).write([data as u64, len as u64, len as u64]) };
        Ok(head as u64)
    }
}

/// 一次激活里进入了、还没有离开的临时主人。`Call::temp` 是最里面的那个，编号是 `id`；外面的依次在 `outer` 里。
/// 循环进入一个，每一轮清空一次，这样循环里的临时值不会攒到激活结束。
#[derive(Clone)]
pub(super) struct Temps {
    id: u64,
    outer: Vec<(u64, Arc<Heap>)>,
    /// 激活开始时 `outer` 有几个。
    base: usize,
}
impl Default for Temps {
    fn default() -> Self {
        Self {
            id: Self::ROOT,
            outer: vec![],
            base: 0,
        }
    }
}
impl Temps {
    /// 激活开始时的临时主人。
    const ROOT: u64 = 2;
    fn find(&self, id: u64) -> Option<usize> {
        self.outer.iter().rposition(|o| o.0 == id)
    }
    /// 进入过的都离开了。
    pub(super) fn closed(&self) -> bool {
        self.outer.len() == self.base
    }
    /// 交给里面的激活（`pay` 的体、`together` 的分支）：外面的主人照样能用。
    pub(super) fn inherit(&self) -> Self {
        Self {
            base: self.outer.len(),
            ..self.clone()
        }
    }
}

/// 主人的编号，1 是线的主人，2 是激活开始时的临时主人。
fn next_owner() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(3);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub(super) fn copy_out(dst: usize, bytes: &[u8]) -> Result<(), String> {
    dst.checked_add(bytes.len()).ok_or("写地址溢出")?;
    if dst == 0 && !bytes.is_empty() {
        return Err("空输出地址".into());
    }
    guard::probe(|| unsafe {
        for (i, &v) in bytes.iter().enumerate() {
            std::ptr::write_volatile((dst + i) as *mut u8, v);
        }
    })
    .map_err(|_| "输出地址无效".to_string())
}
pub(super) fn text(ptr: u64, len: u64) -> Result<String, String> {
    read_str(
        XStr {
            ptr: ptr as *const u8,
            len: len as usize,
        },
        256 << 20,
    )
    .ok_or_else(|| "无效的 UTF-8 字符串或长度".into())
}

// std.text 的 String 参数指向两个机器字。先在故障隔离下复制描述符，
// 再走与其他字符串操作相同的长度、地址和 UTF-8 检查。
fn string_arg(addr: u64) -> Result<String, String> {
    let header = guard::copy_in(addr as usize, 16).ok_or("无效的 String 参数地址")?;
    let ptr = u64::from_le_bytes(header[..8].try_into().unwrap());
    let len = u64::from_le_bytes(header[8..].try_into().unwrap());
    text(ptr, len)
}

fn bytes_arg(addr: u64) -> Result<Vec<u8>, String> {
    let header = guard::copy_in(addr as usize, 16).ok_or("无效的 Bytes 参数地址")?;
    let ptr = usize::from_le_bytes(header[..8].try_into().unwrap());
    let len = usize::from_le_bytes(header[8..].try_into().unwrap());
    if len > 256 << 20 || (len > 0 && ptr == 0) {
        return Err("无效的 Bytes 地址或长度".into());
    }
    guard::copy_in(ptr, len).ok_or_else(|| "无法读取 Bytes".into())
}

impl Call<'_> {
    pub(super) fn owner(&self, id: u64) -> Result<Arc<Heap>, String> {
        match id {
            1 => Ok(self.vm.heap.clone()),
            _ if id == self.temps.id => Ok(self.temp.clone()),
            _ if self.temps.find(id).is_some() => {
                Ok(self.temps.outer[self.temps.find(id).unwrap()].1.clone())
            }
            _ if self.keeper.as_ref().is_some_and(|k| k.0 == id) => {
                Ok(self.keeper.as_ref().unwrap().1.clone())
            }
            _ => self
                .vm
                .owners
                .lock()
                .unwrap()
                .get(&id)
                .cloned()
                .ok_or_else(|| "未知的内存主人".into()),
        }
    }
    fn new_heap(&self) -> Arc<Heap> {
        Heap::new(self.vm.heap.live.clone())
    }
    /// 离开比 `id` 晚进入的主人，让它成为当前的。
    fn back_to(&mut self, id: u64) -> Result<(), String> {
        if id != self.temps.id && self.temps.find(id).is_none() {
            return Err("主人没有进入过，或者已经离开".into());
        }
        while self.temps.id != id {
            (self.temps.id, self.temp) = self.temps.outer.pop().unwrap();
        }
        Ok(())
    }
    pub(super) fn owners(&mut self, op: &str, a: &mut abi::Args) -> Result<(), String> {
        let [x, y, z, ..] = *a;
        match op {
            "owner_strand" => a[0] = 1,
            "owner_call" => a[0] = self.temps.id,
            "owner_new" => {
                a[0] = next_owner();
                let heap = self.new_heap();
                self.vm.owners.lock().unwrap().insert(a[0], heap);
            }
            "owner_free" => {
                let old = self.vm.owners.lock().unwrap().remove(&x);
                old.ok_or("主人无效或已经释放")?;
            }
            "owner_enter" => {
                let heap = self.new_heap();
                let outer = std::mem::replace(&mut self.temp, heap);
                a[0] = next_owner();
                let id = std::mem::replace(&mut self.temps.id, a[0]);
                self.temps.outer.push((id, outer));
            }
            "owner_next" => {
                self.back_to(x)?;
                if Arc::strong_count(&self.temp) == 1 {
                    drop(std::mem::take(&mut *self.temp.blocks.lock().unwrap()))
                } else {
                    self.temp = self.new_heap()
                }
            }
            "owner_leave" => {
                self.back_to(x)?;
                let outer = self.temps.outer.pop();
                (self.temps.id, self.temp) = outer.ok_or("激活开始时的主人不能离开")?;
            }
            "owner_keep" => a[0] = self.keep(x, y as usize, z as usize)? as u64,
            "owner_undo" => {
                a[0] = next_owner();
                self.keeper = Some((a[0], self.new_heap()))
            }
            // 先登记新的，再放掉旧的：中间没有空档。
            // 看得见的值都另存过了，借来的也不用再留。
            "fresh" => {
                self.renew();
                self.loans.clear()
            }
            _ => unreachable!(),
        }
        Ok(())
    }
    fn renew(&mut self) {
        let next = self._reader.is_some().then(|| self.vm.heap.enter());
        self._reader = next
    }
    /// 让 `p` 开头的 `n` 字节活得和 `owner` 一样久。已经在它或者更早进入的主人名下、或者是镜像里的常量时
    /// 不用动；别的（晚进入的主人、线的主人、参数）在 `owner` 名下另存一份。
    fn keep(&self, owner: u64, p: usize, n: usize) -> Result<usize, String> {
        if n == 0 {
            return Ok(p);
        }
        let outer = &self.temps.outer;
        let (own, earlier) = if owner == self.temps.id {
            (&self.temp, &outer[..])
        } else {
            let at = self.temps.find(owner);
            let at = at.ok_or("主人没有进入过，或者已经离开")?;
            (&outer[at].1, &outer[..at])
        };
        if own.holds(p) || earlier.iter().any(|o| o.1.holds(p)) || self.vm.in_image(p) {
            return Ok(p);
        }
        let bytes = guard::copy_in(p, n).ok_or("要留下的内容无法读取")?;
        let q = own.alloc(n, 1)?;
        copy_out(q, &bytes)?;
        Ok(q)
    }
    pub(super) fn native(&self, op: &str, a: &mut abi::Args) -> Result<(), String> {
        // 标量结果覆盖参数区的第一个字。不分配内存，所以不看主人，镜像给的是空的。
        if let Some(value) = self.scalar(op, a)? {
            a[0] = value;
            return Ok(());
        }
        let owner = if op.starts_with("std.") {
            self.temp.clone()
        } else {
            self.owner(a[0])?
        };
        // String 由调用方给出结果槽。只把字节缓冲区分配在指定主人下。
        if op == "native.text_decode_lossy" {
            let bytes = bytes_arg(a[2])?;
            let (ptr, len) = owner.string(x_native::text_decode_lossy(&bytes))?;
            let mut result = [0u8; 16];
            result[..8].copy_from_slice(&ptr.to_le_bytes());
            result[8..].copy_from_slice(&len.to_le_bytes());
            return copy_out(a[1] as usize, &result);
        }
        let digest = match op {
            "native.hash_sha256" => Some(x_native::hash_sha256(&bytes_arg(a[2])?)),
            "native.hash_hmac_sha256" => Some(x_native::hash_hmac_sha256(
                &bytes_arg(a[2])?,
                &bytes_arg(a[3])?,
            )),
            _ => None,
        };
        if let Some(digest) = digest {
            let ptr = owner.alloc(digest.len(), 1)?;
            copy_out(ptr, &digest)?;
            let mut result = [0u8; 16];
            result[..8].copy_from_slice(&(ptr as u64).to_le_bytes());
            result[8..].copy_from_slice(&(digest.len() as u64).to_le_bytes());
            return copy_out(a[1] as usize, &result);
        }
        let value = match op {
            "native.fmt_f32" => x_native::fmt_f32(f32::from_bits(a[1] as u32)),
            "native.fmt_f64" => x_native::fmt_f64(f64::from_bits(a[1])),
            "native.str_trim" => x_native::str_trim(&text(a[1], a[2])?),
            "native.str_upper" => x_native::str_upper(&text(a[1], a[2])?),
            "native.str_lower" => x_native::str_lower(&text(a[1], a[2])?),
            "std.fmt.f32" => x_native::fmt_f32(f32::from_bits(a[0] as u32)),
            "std.text.concat3" => text(a[0], a[1])? + &text(a[2], a[3])? + &text(a[4], a[5])?,
            _ => return Err(format!("未知原生操作 {op}")),
        };
        (a[0], a[1]) = owner.string(value)?;
        Ok(())
    }
    /// 结果是一个数或真假的原生函数。别的操作是 `None`。
    fn scalar(&self, op: &str, a: &abi::Args) -> Result<Option<u64>, String> {
        Ok(match op {
            "native.text_utf8_ok" => Some(u64::from(x_native::text_utf8_ok(&bytes_arg(a[1])?))),
            "native.text_float_ok" => Some(u64::from(x_native::text_float_ok(&string_arg(a[1])?))),
            "native.text_float_of" => Some(
                x_native::text_float_of(&string_arg(a[1])?)
                    .ok_or("无效的浮点数写法")?
                    .to_bits(),
            ),
            "native.time_now_ns" => Some(self.vm.now_ns() as u64),
            "native.time_mono_ns" => Some(self.vm.mono_ns() as u64),
            // 测试里系统给的种子是固定的，本机的时区是 UTC，在哪台机器上跑都一样。
            "native.random_system_seed" if self.vm.clock.is_virtual() => Some(1),
            "native.random_system_seed" => Some(x_native::random_system_seed() as u64),
            "native.date_offset_at" if self.vm.clock.is_virtual() => Some(0),
            "native.date_offset_at" => Some(x_native::date_offset_at(a[1] as i64) as u64),
            _ => op
                .strip_prefix("native.math_")
                .and_then(|name| x_native::math(name, f64::from_bits(a[1]), f64::from_bits(a[2])))
                .map(f64::to_bits),
        })
    }
}
