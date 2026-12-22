//! 机器码使用的地址必须稳定。每块分别分配，在所属主人的最后一个引用释放时回收。
use super::*;
use std::alloc::{alloc_zeroed, dealloc, Layout};

pub(super) struct Block {
    addr: usize,
    layout: Layout,
    live: Arc<AtomicUsize>,
}
impl Drop for Block {
    fn drop(&mut self) {
        unsafe { dealloc(self.addr as *mut u8, self.layout) }
        self.live.fetch_sub(self.layout.size(), Ordering::Relaxed);
    }
}

pub(super) struct Heap {
    pub live: Arc<AtomicUsize>,
    blocks: Mutex<HashMap<usize, Block>>,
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
    pub fn string(&self, s: String) -> Result<(u64, u64), String> {
        let p = self.alloc(s.len(), 1)?;
        unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), p as *mut u8, s.len()) };
        Ok((p as u64, s.len() as u64))
    }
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
            2 => Ok(self.temp.clone()),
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
    pub(super) fn native(&self, op: &str, a: &mut abi::Args) -> Result<(), String> {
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
        // 标量结果覆盖参数区的第一个字，不在 owner 下分配结果槽。
        let scalar = match op {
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
        };
        if let Some(value) = scalar {
            a[0] = value;
            return Ok(());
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
}
