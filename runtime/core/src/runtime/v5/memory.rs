//! 机器码使用的地址必须稳定。
//!
//! - 线自己的内存：每块分别向系统要，换下来的等当时已经开始的激活都结束才回收。
//! - 临时主人：小块从大块里依次切，主人没了整块一起放；循环每一轮清空时留着正在切的那个大块接着用。
use super::*;
use std::alloc::{alloc_zeroed, dealloc, Layout};
use x_execution::{Generations, Reader};

pub(super) struct Block {
    addr: usize,
    layout: Layout,
    live: Arc<AtomicUsize>,
    /// 用来切小块的。
    cut: bool,
}
impl Block {
    /// 内容都是 0。
    fn new(size: usize, align: usize, live: &Arc<AtomicUsize>) -> Result<Self, String> {
        let layout = Layout::from_size_align(size.max(1), align).map_err(|_| "invalid allocation layout")?;
        let addr = unsafe { alloc_zeroed(layout) } as usize;
        if addr == 0 {
            return Err("the strand is out of memory".into());
        }
        live.fetch_add(layout.size(), Ordering::Relaxed);
        Ok(Self {
            addr,
            layout,
            live: live.clone(),
            cut: false,
        })
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        spoil(self.addr, self.layout.size());
        unsafe { dealloc(self.addr as *mut u8, self.layout) }
        self.live.fetch_sub(self.layout.size(), Ordering::Relaxed);
    }
}
/// 开发版里把放掉的内存涂花：还有人在读的话，马上看得出来。
fn spoil(addr: usize, size: usize) {
    if cfg!(debug_assertions) {
        unsafe { (addr as *mut u8).write_bytes(0xDD, size) }
    }
}

/// 这么大以内的算小块。
const SMALL: usize = 1024;
/// 大块从这么大开始，每次加倍。
const LEAST: usize = 512;
const MOST: usize = 256 * 1024;

/// 正在切的大块。每一小块前面有 8 个字节，写着它的地址和大小。
#[derive(Default)]
struct Cuts {
    start: usize,
    /// 切到哪里了。
    cur: usize,
    end: usize,
    /// 从这里往后还没有用过，都是 0。
    clean: usize,
    /// 单独放掉的小块，一样大的串在一起：下一块的地址写在这一块的开头。
    free: Option<Box<[usize; SMALL / 8 + 1]>>,
}
impl Cuts {
    /// `size` 是 8 的倍数。装不下时返回 `None`。
    #[inline]
    fn cut(&mut self, size: usize) -> Option<usize> {
        let freed = self.free.as_mut().map(|f| &mut f[size / 8]);
        if let Some(first) = freed.filter(|p| **p != 0) {
            let p = *first;
            unsafe {
                *first = (p as *const usize).read();
                (p as *mut u8).write_bytes(0, size);
                Self::label(p, size)
            }
            return Some(p);
        }
        if self.end - self.cur < size + 8 {
            return None;
        }
        let p = self.cur + 8;
        self.cur = p + size;
        unsafe {
            if p < self.clean {
                (p as *mut u8).write_bytes(0, size.min(self.clean - p))
            }
            Self::label(p, size)
        }
        self.clean = self.clean.max(self.cur);
        Some(p)
    }
    unsafe fn label(p: usize, size: usize) {
        ((p - 8) as *mut usize).write(p << 16 | size)
    }
    /// 换一个大块，至少装得下 `size`。
    fn grow(&mut self, size: usize, live: &Arc<AtomicUsize>) -> Result<Block, String> {
        let next = (2 * (self.end - self.start)).clamp(LEAST, MOST);
        let mut block = Block::new(next.max(size + 8), 8, live)?;
        block.cut = true;
        (self.start, self.cur, self.clean) = (block.addr, block.addr, block.addr);
        self.end = block.addr + block.layout.size();
        Ok(block)
    }
    /// 放掉大块 `block` 里从 `p` 开始的一小块。不是一小块的开头时返回 `false`。
    fn give(&mut self, block: &Block, p: usize) -> bool {
        let inside = p - block.addr >= 8 && p.is_multiple_of(8);
        let label = if inside { unsafe { ((p - 8) as *const usize).read() } } else { 0 };
        let size = label & 0xFFFF;
        if size == 0 || label != p << 16 | size {
            return false;
        }
        spoil(p, size);
        let free = self.free.get_or_insert_with(|| Box::new([0; SMALL / 8 + 1]));
        unsafe {
            ((p - 8) as *mut usize).write(0);
            (p as *mut usize).write(free[size / 8]);
        }
        free[size / 8] = p;
        true
    }
    fn rewind(&mut self) {
        spoil(self.start, self.cur - self.start);
        self.cur = self.start;
        if let Some(free) = &mut self.free {
            free.fill(0)
        }
    }
}

#[derive(Default)]
struct Room {
    /// 向系统要来的每一块，包括用来切的。
    blocks: BTreeMap<usize, Block>,
    cuts: Cuts,
}
impl Room {
    /// `p` 指在哪一块里。
    fn find(&self, p: usize) -> Option<&Block> {
        let block = self.blocks.range(..=p).next_back()?.1;
        (p - block.addr < block.layout.size()).then_some(block)
    }
    fn whole(&mut self, block: Block) -> usize {
        let addr = block.addr;
        self.blocks.insert(addr, block);
        addr
    }
}

pub(super) struct Heap {
    pub live: Arc<AtomicUsize>,
    room: Mutex<Room>,
    /// 只有线自己的内存才有。
    generations: Option<Generations<Block>>,
}
impl Heap {
    /// 临时主人。
    pub fn new(live: Arc<AtomicUsize>) -> Arc<Self> {
        Arc::new(Self {
            live,
            room: Mutex::default(),
            generations: None,
        })
    }
    /// 线自己的内存。
    pub fn lasting(live: Arc<AtomicUsize>) -> Arc<Self> {
        Arc::new(Self {
            live,
            room: Mutex::default(),
            generations: Some(Generations::default()),
        })
    }
    pub fn alloc(&self, size: usize, align: usize) -> Result<usize, String> {
        if self.generations.is_some() || size > SMALL || !matches!(align, 1 | 2 | 4 | 8) {
            let block = Block::new(size, align, &self.live)?;
            return Ok(self.room.lock().unwrap().whole(block));
        }
        let size = size.max(1).next_multiple_of(8);
        let mut room = self.room.lock().unwrap();
        if let Some(p) = room.cuts.cut(size) {
            return Ok(p);
        }
        let block = room.cuts.grow(size, &self.live)?;
        room.whole(block);
        Ok(room.cuts.cut(size).unwrap())
    }
    /// 一次激活开始。它在的时候，换下来的内存先不回收。
    pub(super) fn enter(&self) -> Option<Reader<Block>> {
        self.generations.as_ref().map(Generations::enter)
    }
    pub fn free(&self, addr: usize) -> Result<(), String> {
        const FOREIGN: &str = "the released value does not belong to this memory owner";
        if addr == 0 {
            return Ok(());
        }
        let mut room = self.room.lock().unwrap();
        let Room { blocks, cuts } = &mut *room;
        let near = blocks.range(..=addr).next_back().map(|b| b.1);
        if let Some(block) = near.filter(|b| b.cut && addr - b.addr < b.layout.size()) {
            return if cuts.give(block, addr) { Ok(()) } else { Err(FOREIGN.into()) };
        }
        let old = blocks.remove(&addr).ok_or(FOREIGN)?;
        drop(room);
        if let Some(generations) = &self.generations {
            generations.retire(old)
        }
        Ok(())
    }
    /// 名下的全部放掉，留着正在切的大块。
    fn clear(&mut self) {
        let Room { blocks, cuts } = self.room.get_mut().unwrap();
        if blocks.len() > usize::from(cuts.start != 0) {
            blocks.retain(|&addr, _| addr == cuts.start)
        }
        if cuts.cur != cuts.start {
            cuts.rewind()
        }
    }
    /// `p` 是不是指在这个主人名下的某一块里。
    fn holds(&self, p: usize) -> bool {
        self.room.lock().unwrap().find(p).is_some()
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
    dst.checked_add(bytes.len()).ok_or("write address overflow")?;
    if dst == 0 && !bytes.is_empty() {
        return Err("empty output address".into());
    }
    guard::probe(|| unsafe {
        for (i, &v) in bytes.iter().enumerate() {
            std::ptr::write_volatile((dst + i) as *mut u8, v);
        }
    })
    .map_err(|_| "invalid output address".to_string())
}
pub(super) fn text(ptr: u64, len: u64) -> Result<String, String> {
    read_str(
        XStr {
            ptr: ptr as *const u8,
            len: len as usize,
        },
        256 << 20,
    )
    .ok_or_else(|| "invalid UTF-8 string or length".into())
}

// std.text 的 String 参数指向两个机器字。先在故障隔离下复制描述符，
// 再走与其他字符串操作相同的长度、地址和 UTF-8 检查。
fn string_arg(addr: u64) -> Result<String, String> {
    let header = guard::copy_in(addr as usize, 16).ok_or("invalid String argument address")?;
    let ptr = u64::from_le_bytes(header[..8].try_into().unwrap());
    let len = u64::from_le_bytes(header[8..].try_into().unwrap());
    text(ptr, len)
}

fn bytes_arg(addr: u64) -> Result<Vec<u8>, String> {
    let header = guard::copy_in(addr as usize, 16).ok_or("invalid Bytes argument address")?;
    let ptr = usize::from_le_bytes(header[..8].try_into().unwrap());
    let len = usize::from_le_bytes(header[8..].try_into().unwrap());
    if len > 256 << 20 || (len > 0 && ptr == 0) {
        return Err("invalid Bytes address or length".into());
    }
    guard::copy_in(ptr, len).ok_or_else(|| "cannot read Bytes".into())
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
                .ok_or_else(|| "unknown memory owner".into()),
        }
    }
    fn new_heap(&self) -> Arc<Heap> {
        Heap::new(self.vm.heap.live.clone())
    }
    /// 循环又一轮：清空 `id`。
    fn next_round(&mut self, id: u64) -> Result<(), String> {
        self.back_to(id)?;
        match Arc::get_mut(&mut self.temp) {
            Some(heap) => heap.clear(),
            None => self.temp = self.new_heap(),
        }
        Ok(())
    }
    /// 离开比 `id` 晚进入的主人，让它成为当前的。
    fn back_to(&mut self, id: u64) -> Result<(), String> {
        if id != self.temps.id && self.temps.find(id).is_none() {
            return Err("the memory owner was never entered, or it was already left".into());
        }
        while self.temps.id != id {
            (self.temps.id, self.temp) = self.temps.outer.pop().unwrap();
        }
        Ok(())
    }
    /// 用得最多、又不会停下来的几个，按操作号直接做，不比名字。别的返回 `None`，照常走 `operation`。
    #[inline]
    pub(super) fn quick(&mut self, op: u32, a: &mut abi::Args) -> Option<Result<(), String>> {
        const fn code(name: &str) -> u32 {
            match v6::opcode(name) {
                Some(n) => n as u32,
                None => panic!("there is no such host operation"),
            }
        }
        const STATE: u32 = code("state");
        const STRAND: u32 = code("owner_strand");
        const CALL: u32 = code("owner_call");
        const ALLOC: u32 = code("alloc");
        const NEXT: u32 = code("owner_next");
        const KEEP: u32 = code("owner_keep");
        match op {
            STATE if self.snapshot.is_none() => a[0] = self.vm.state as u64,
            STRAND => a[0] = 1,
            CALL => a[0] = self.temps.id,
            ALLOC => {
                let heap = match a[0] {
                    1 => &self.vm.heap,
                    id if id == self.temps.id => &self.temp,
                    _ => return None,
                };
                match heap.alloc(a[1] as usize, a[2] as usize) {
                    Ok(p) => a[0] = p as u64,
                    Err(e) => return Some(Err(e)),
                }
            }
            // 这两个 v5 的镜像不能用。
            NEXT if self.vm.spec.info.abi_version == v6::VERSION => {
                return Some(self.next_round(a[0]))
            }
            KEEP if self.vm.spec.info.abi_version == v6::VERSION => {
                match self.keep(a[0], a[1] as usize, a[2] as usize) {
                    Ok(p) => a[0] = p as u64,
                    Err(e) => return Some(Err(e)),
                }
            }
            _ => return None,
        }
        Some(Ok(()))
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
                old.ok_or("the memory owner is invalid or already released")?;
            }
            "owner_enter" => {
                let heap = self.new_heap();
                let outer = std::mem::replace(&mut self.temp, heap);
                a[0] = next_owner();
                let id = std::mem::replace(&mut self.temps.id, a[0]);
                self.temps.outer.push((id, outer));
            }
            "owner_next" => self.next_round(x)?,
            "owner_leave" => {
                self.back_to(x)?;
                let outer = self.temps.outer.pop();
                (self.temps.id, self.temp) = outer.ok_or("the memory owner from the start of the activation cannot be left")?;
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
        let next = self._reader.is_some().then(|| self.vm.heap.enter()).flatten();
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
            let at = at.ok_or("the memory owner was never entered, or it was already left")?;
            (&outer[at].1, &outer[..at])
        };
        if own.holds(p) || earlier.iter().any(|o| o.1.holds(p)) || self.vm.in_image(p) {
            return Ok(p);
        }
        let bytes = guard::copy_in(p, n).ok_or("cannot read the content to keep")?;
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
        if op == "native.text_graphemes" {
            a[0] = owner.strings(x_native::text_graphemes(&string_arg(a[1])?))?;
            return Ok(());
        }
        // String 由调用方给出结果槽。只把字节缓冲区分配在指定主人下。
        let text_of = match op {
            "native.text_decode_lossy" => Some(x_native::text_decode_lossy(&bytes_arg(a[2])?)),
            "native.text_normalize" => Some(
                x_native::text_normalize(&string_arg(a[2])?, a[3] as i64)
                    .ok_or("the normalization form must be from 0 to 3")?,
            ),
            _ => None,
        };
        if let Some(text) = text_of {
            let (ptr, len) = owner.string(text)?;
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
            _ => return Err(format!("unknown native operation {op}")),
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
                    .ok_or("invalid float")?
                    .to_bits(),
            ),
            "native.text_is_letter"
            | "native.text_is_digit"
            | "native.text_is_space"
            | "native.text_is_upper"
            | "native.text_is_lower" => {
                let c = char::from_u32(a[1] as u32).ok_or("invalid character")?;
                x_native::text_is(&op["native.text_is_".len()..], c).map(u64::from)
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 随机地要、放、清空：各块不重叠，给出去时都是 0，单独放掉的会再用，最后一个字节都不剩。
    #[test]
    fn temporary_blocks() {
        let live = Arc::new(AtomicUsize::new(0));
        let mut seed = 7u64;
        let mut below = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let mut heap = Heap::new(live.clone());
        let mut held: BTreeMap<usize, usize> = BTreeMap::new();
        for _ in 0..200_000 {
            match below(1000) {
                0 => {
                    Arc::get_mut(&mut heap).unwrap().clear();
                    held.clear();
                }
                1..400 if !held.is_empty() => {
                    let from = held.keys().nth(below(held.len().min(50) as u64) as usize);
                    let (p, size) = held.remove_entry(&from.copied().unwrap()).unwrap();
                    assert!(heap.holds(p) && heap.holds(p + size - 1));
                    heap.free(p).unwrap();
                    assert!(heap.free(p).is_err(), "released twice");
                }
                _ => {
                    let most = if below(20) == 0 { 5000 } else { 100 };
                    let size = 1 + below(most) as usize;
                    let align = 1 << below(4);
                    let p = heap.alloc(size, align).unwrap();
                    assert!(p.is_multiple_of(align));
                    let bytes = unsafe { std::slice::from_raw_parts_mut(p as *mut u8, size) };
                    assert!(bytes.iter().all(|&b| b == 0), "the content is not 0");
                    // 写满：别的块受影响的话，它们的长度就对不上了。
                    bytes.fill(0xFF);
                    let before = held.range(..=p).next_back();
                    assert!(before.is_none_or(|(q, n)| q + n <= p), "overlaps the previous block");
                    assert!(held.range(p..).next().is_none_or(|(q, _)| p + size <= *q));
                    held.insert(p, size);
                    assert!(size == 1 || heap.free(p + 1).is_err(), "not the start of a block");
                }
            }
        }
        assert!(live.load(Ordering::Relaxed) > 0);
        drop(heap);
        assert_eq!(live.load(Ordering::Relaxed), 0);
    }

    /// 清空以后留着的大块接着用，不再向系统要。
    #[test]
    fn rounds_reuse_the_chunk() {
        let live = Arc::new(AtomicUsize::new(0));
        let mut heap = Heap::new(live.clone());
        let mut most = 0;
        for round in 0..1000 {
            for _ in 0..100 {
                heap.alloc(40, 8).unwrap();
            }
            heap.alloc(9000, 8).unwrap();
            let now = live.load(Ordering::Relaxed);
            assert!(round < 5 || now <= most, "grows in every round");
            most = most.max(now);
            Arc::get_mut(&mut heap).unwrap().clear();
        }
        assert!(live.load(Ordering::Relaxed) < 16 * 1024);
    }

    /// 线自己的内存：等当时已经开始的激活都结束才回收。
    #[test]
    fn lasting_blocks_wait() {
        let live = Arc::new(AtomicUsize::new(0));
        let heap = Heap::lasting(live.clone());
        let p = heap.alloc(64, 8).unwrap();
        let reader = heap.enter();
        heap.free(p).unwrap();
        assert_eq!(live.load(Ordering::Relaxed), 64);
        drop(reader);
        assert_eq!(live.load(Ordering::Relaxed), 0);
        assert!(heap.free(p).is_err());
    }
}
