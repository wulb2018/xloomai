//! 自研线镜像映射器：不经过 LoadLibrary。
//!
//! 系统加载器做的事里，这里只做线需要的那几件：
//! 解析 PE 头 → 申请一块地址空间 → 按节复制 → 修正重定位 → 登记异常展开表 →
//! 按节设置页保护（代码只读可执行、数据可写不可执行）→ 查导出表找到 `x_strand_v0`。
//!
//! 系统加载器额外做的事一概不做，并拒绝需要它们的镜像：
//! - 不解析导入表：线不能依赖任何 DLL，外部能力只能经 HostApi 获得；
//! - 不执行入口函数（DllMain），不初始化 C 运行库，不分配 TLS；
//! - 不进系统的模块链表。卸载就是注销展开表、把整块地址空间还给系统。

use crate::{guard, win};
use std::ffi::c_void;
use std::path::Path;
use x_abi::{StrandDesc, ABI_VERSION};

const PAGE: usize = 4096;
const MAX_IMAGE: usize = 256 << 20;

const DIR_EXPORT: usize = 0;
const DIR_IMPORT: usize = 1;
const DIR_EXCEPTION: usize = 3;
const DIR_BASERELOC: usize = 5;
const DIR_TLS: usize = 9;
const DIR_LOAD_CONFIG: usize = 10;
const DIR_DELAY_IMPORT: usize = 13;
const DIR_CLR: usize = 14;

const SCN_EXECUTE: u32 = 0x2000_0000;
const SCN_WRITE: u32 = 0x8000_0000;

/// 映射后一节的情况。
#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub rva: u32,
    pub size: u32,
    pub protect: &'static str,
}

/// 映射过程的记录，供检查工具展示。
#[derive(Debug, Clone, Default)]
pub struct ImageInfo {
    pub file_size: usize,
    pub image_size: usize,
    pub preferred_base: u64,
    pub sections: Vec<Section>,
    pub relocations: usize,
    pub unwind_entries: usize,
    pub exports: Vec<(String, u32)>,
}

pub struct MappedImage {
    base: *mut u8,
    size: usize,
    unwind: *mut c_void,
    registered: bool,
    desc: *const StrandDesc,
    info: ImageInfo,
}

fn field<const N: usize>(b: &[u8], off: usize) -> Result<[u8; N], String> {
    off.checked_add(N)
        .and_then(|end| b.get(off..end))
        .map(|s| s.try_into().unwrap())
        .ok_or_else(|| format!("PE 头越界（偏移 {off:#x}）"))
}
fn u16_at(b: &[u8], off: usize) -> Result<u16, String> {
    Ok(u16::from_le_bytes(field(b, off)?))
}
fn u32_at(b: &[u8], off: usize) -> Result<u32, String> {
    Ok(u32::from_le_bytes(field(b, off)?))
}
fn u64_at(b: &[u8], off: usize) -> Result<u64, String> {
    Ok(u64::from_le_bytes(field(b, off)?))
}

fn align_up(x: usize, a: usize) -> usize {
    (x + a - 1) & !(a - 1)
}

impl MappedImage {
    pub fn load(path: &Path) -> Result<MappedImage, String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("读取线 {} 失败：{e}", path.display()))?;
        Self::from_bytes(&bytes).map_err(|e| format!("{}：{e}", path.display()))
    }

    pub fn from_bytes(b: &[u8]) -> Result<MappedImage, String> {
        // ---- 头部校验 ----
        if u16_at(b, 0)? != 0x5A4D {
            return Err("不是 PE 文件（缺少 MZ 头）".into());
        }
        let nt = u32_at(b, 0x3C)? as usize;
        if u32_at(b, nt)? != 0x4550 {
            return Err("不是 PE 文件（缺少 PE 签名）".into());
        }
        let fh = nt + 4;
        if u16_at(b, fh)? != 0x8664 {
            return Err("只支持 x86-64 镜像".into());
        }
        let nsec = u16_at(b, fh + 2)? as usize;
        let opt_size = u16_at(b, fh + 16)? as usize;
        if u16_at(b, fh + 18)? & 0x2000 == 0 {
            return Err("不是 DLL 镜像".into());
        }
        let opt = fh + 20;
        if u16_at(b, opt)? != 0x20B {
            return Err("需要 PE32+ 格式".into());
        }
        let entry = u32_at(b, opt + 16)?;
        let preferred = u64_at(b, opt + 24)?;
        let sect_align = u32_at(b, opt + 32)? as usize;
        let size = u32_at(b, opt + 56)? as usize;
        let hdr_size = u32_at(b, opt + 60)? as usize;
        let ndirs = u32_at(b, opt + 108)? as usize;
        let dir = |i: usize| -> Result<(usize, usize), String> {
            if i >= ndirs {
                return Ok((0, 0));
            }
            let at = opt + 112 + i * 8;
            Ok((u32_at(b, at)? as usize, u32_at(b, at + 4)? as usize))
        };

        for (i, what) in [
            (
                DIR_IMPORT,
                "导入表：线不能依赖任何 DLL，外部能力只能经 HostApi 获得",
            ),
            (DIR_DELAY_IMPORT, "延迟导入表"),
            (DIR_TLS, "线程局部存储（TLS）"),
            (
                DIR_LOAD_CONFIG,
                "加载配置（CFG / 安全 cookie，需要 C 运行库）",
            ),
            (DIR_CLR, ".NET 元数据"),
        ] {
            if dir(i)?.1 != 0 {
                return Err(format!("拒绝映射：镜像带{what}"));
            }
        }
        if entry != 0 {
            return Err("拒绝映射：镜像有入口函数（DllMain），线不允许在加载时执行代码".into());
        }
        if sect_align != PAGE {
            return Err(format!("节对齐必须是 4 KiB，实际 {sect_align}"));
        }
        if size == 0 || size > MAX_IMAGE || hdr_size > size || hdr_size > b.len() {
            return Err("镜像尺寸字段不合理".into());
        }

        // ---- 申请地址空间，先全部可读写 ----
        let base = unsafe {
            win::VirtualAlloc(
                std::ptr::null_mut(),
                size,
                win::MEM_COMMIT | win::MEM_RESERVE,
                win::PAGE_READWRITE,
            )
        } as *mut u8;
        if base.is_null() {
            return Err(format!("申请 {size} 字节地址空间失败"));
        }
        // 从这里起任何错误返回都会经 Drop 归还地址空间。
        let mut img = MappedImage {
            base,
            size,
            unwind: std::ptr::null_mut(),
            registered: false,
            desc: std::ptr::null(),
            info: ImageInfo {
                file_size: b.len(),
                image_size: size,
                preferred_base: preferred,
                ..Default::default()
            },
        };

        // ---- 复制头部与各节 ----
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), base, hdr_size) };
        let mut layout = Vec::with_capacity(nsec);
        for i in 0..nsec {
            let s = opt + opt_size + i * 40;
            let raw_name = field::<8>(b, s)?;
            let name = String::from_utf8_lossy(&raw_name)
                .trim_end_matches('\0')
                .to_string();
            let vsize = u32_at(b, s + 8)? as usize;
            let va = u32_at(b, s + 12)? as usize;
            let raw_size = u32_at(b, s + 16)? as usize;
            let raw_ptr = u32_at(b, s + 20)? as usize;
            let chars = u32_at(b, s + 36)?;
            let mem_size = if vsize == 0 { raw_size } else { vsize };
            let copy = raw_size.min(mem_size);
            if va < hdr_size || va.checked_add(mem_size).is_none_or(|e| e > size) {
                return Err(format!("节 {name} 超出镜像范围"));
            }
            let src = raw_ptr
                .checked_add(copy)
                .and_then(|e| b.get(raw_ptr..e))
                .ok_or_else(|| format!("节 {name} 的文件数据越界"))?;
            unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), base.add(va), copy) };
            layout.push((name, va, mem_size, chars));
        }

        // ---- 重定位：镜像没放在首选基址上，修正所有绝对地址 ----
        let delta = (base as u64).wrapping_sub(preferred);
        let (rrva, rsize) = dir(DIR_BASERELOC)?;
        let rend = rrva
            .checked_add(rsize)
            .filter(|e| *e <= size)
            .ok_or("重定位表越界")?;
        let mut off = rrva;
        while off + 8 <= rend {
            let page = img.rd32(off)? as usize;
            let block = img.rd32(off + 4)? as usize;
            if block < 8 || off + block > rend {
                return Err("重定位块损坏".into());
            }
            for k in 0..(block - 8) / 2 {
                let e = img.rd16(off + 8 + 2 * k)?;
                match e >> 12 {
                    0 => {} // 对齐填充
                    10 => {
                        let at = page + (e & 0xFFF) as usize;
                        if at + 8 > size {
                            return Err("重定位目标越界".into());
                        }
                        unsafe {
                            let p = base.add(at) as *mut u64;
                            p.write_unaligned(p.read_unaligned().wrapping_add(delta));
                        }
                        img.info.relocations += 1;
                    }
                    t => return Err(format!("不支持的重定位类型 {t}")),
                }
            }
            off += block;
        }

        // ---- 导出表：找 x_strand_v0 ----
        let (erva, esize) = dir(DIR_EXPORT)?;
        if esize == 0 {
            return Err("没有导出表，不是 X 线".into());
        }
        let nfun = img.rd32(erva + 20)? as usize;
        let nnames = img.rd32(erva + 24)? as usize;
        let afun = img.rd32(erva + 28)? as usize;
        let anames = img.rd32(erva + 32)? as usize;
        let aord = img.rd32(erva + 36)? as usize;
        let mut entry_rva = None;
        for k in 0..nnames {
            let name = img.cstr(img.rd32(anames + 4 * k)? as usize)?;
            let ord = img.rd16(aord + 2 * k)? as usize;
            if ord >= nfun {
                return Err("导出序号越界".into());
            }
            let frva = img.rd32(afun + 4 * ord)?;
            if (frva as usize) >= erva && (frva as usize) < erva + esize {
                return Err(format!("导出 {name} 是转发项，线不允许转发到别的 DLL"));
            }
            if name.as_bytes() == x_abi::ENTRY_SYMBOL.strip_suffix(&[0]).unwrap() {
                entry_rva = Some(frva as usize);
            }
            img.info.exports.push((name, frva));
        }
        let entry_rva = entry_rva.ok_or("没有导出 x_strand_v0，不是 X 线")?;

        // ---- 页保护：W^X ----
        img.protect(0, hdr_size, win::PAGE_READONLY)?;
        let mut entry_executable = false;
        for (name, va, mem_size, chars) in layout {
            if mem_size == 0 {
                continue;
            }
            let (prot, label) = match (chars & SCN_EXECUTE != 0, chars & SCN_WRITE != 0) {
                (true, true) => return Err(format!("节 {name} 同时可写可执行，违反 W^X")),
                (true, false) => (win::PAGE_EXECUTE_READ, "r-x"),
                (false, true) => (win::PAGE_READWRITE, "rw-"),
                (false, false) => (win::PAGE_READONLY, "r--"),
            };
            if label == "r-x" && entry_rva >= va && entry_rva < va + mem_size {
                entry_executable = true;
            }
            img.protect(va, mem_size, prot)?;
            img.info.sections.push(Section {
                name,
                rva: va as u32,
                size: mem_size as u32,
                protect: label,
            });
        }
        if !entry_executable {
            return Err("x_strand_v0 不在可执行节里".into());
        }
        unsafe {
            win::FlushInstructionCache(win::GetCurrentProcess(), base as *const c_void, size)
        };

        // ---- 异常展开表：让系统能在线代码里正确回溯栈 ----
        let (xrva, xsize) = dir(DIR_EXCEPTION)?;
        if xsize >= 12 && xrva + xsize <= size {
            let table = unsafe { base.add(xrva) } as *mut c_void;
            let n = (xsize / 12) as u32;
            if unsafe { win::RtlAddFunctionTable(table, n, base as u64) } == 0 {
                return Err("登记异常展开表失败".into());
            }
            img.unwind = table;
            img.info.unwind_entries = n as usize;
        }

        // 登记给故障隔离：此后这段代码里的 panic / 异常都会被拦下。
        guard::register_image(base as usize, base as usize + size)?;
        img.registered = true;

        // ---- 读线描述 ----
        let f: extern "win64" fn() -> *const StrandDesc =
            unsafe { std::mem::transmute(base.add(entry_rva)) };
        let desc =
            guard::call(|| f()).map_err(|e| format!("x_strand_v0 出故障：{}", e.describe()))?;
        let lo = base as usize;
        if !desc.is_aligned()
            || (desc as usize) < lo
            || (desc as usize - lo) > size.saturating_sub(std::mem::size_of::<StrandDesc>())
        {
            return Err("x_strand_v0 返回的描述不在镜像内".into());
        }
        let version = unsafe { (*desc).abi_version };
        if !matches!(
            version,
            ABI_VERSION | x_abi::v5::VERSION | x_abi::v6::VERSION
        ) {
            return Err(format!(
                "ABI 版本不符：线 {version}，运行时支持 v4、v5 和 v6"
            ));
        }
        // 先以整数检查地址。空指针本身就不能解释成 Rust 的函数指针。
        if version >= x_abi::v5::VERSION
            && (desc as usize)
                .wrapping_sub(lo)
                .checked_add(std::mem::size_of::<x_abi::v5::Descriptor>())
                .is_none_or(|end| end > size)
        {
            return Err("ABI v5/v6 描述符超出镜像".into());
        }
        let activate = unsafe { std::ptr::addr_of!((*desc).activate).cast::<usize>().read() };
        if !img.executable(activate) {
            return Err("织入函数不在可执行节里".into());
        }
        img.desc = desc;
        Ok(img)
    }

    fn rd16(&self, off: usize) -> Result<u16, String> {
        if off + 2 > self.size {
            return Err(format!("镜像内读取越界（{off:#x}）"));
        }
        Ok(unsafe { (self.base.add(off) as *const u16).read_unaligned() })
    }

    fn rd32(&self, off: usize) -> Result<u32, String> {
        if off + 4 > self.size {
            return Err(format!("镜像内读取越界（{off:#x}）"));
        }
        Ok(unsafe { (self.base.add(off) as *const u32).read_unaligned() })
    }

    fn cstr(&self, off: usize) -> Result<String, String> {
        if off >= self.size {
            return Err("导出名越界".into());
        }
        let mut end = off;
        while end < self.size && unsafe { *self.base.add(end) } != 0 {
            end += 1;
            if end - off > 256 {
                return Err("导出名过长".into());
            }
        }
        if end == self.size {
            return Err("导出名缺少结束符".into());
        }
        let s = unsafe { std::slice::from_raw_parts(self.base.add(off), end - off) };
        Ok(String::from_utf8_lossy(s).into_owned())
    }

    fn protect(&self, off: usize, len: usize, prot: u32) -> Result<(), String> {
        let mut old = 0u32;
        let ok = unsafe {
            win::VirtualProtect(
                self.base.add(off) as *mut c_void,
                align_up(len, PAGE),
                prot,
                &mut old,
            )
        };
        if ok == 0 {
            return Err(format!("设置页保护失败（偏移 {off:#x}）"));
        }
        Ok(())
    }

    pub fn desc(&self) -> *const StrandDesc {
        self.desc
    }

    pub fn name(&self) -> Result<&str, String> {
        let name = unsafe { (*self.desc).name };
        let rva = (name.ptr as usize).wrapping_sub(self.base as usize);
        let bytes = self.bytes(rva, name.len);
        if bytes.len() != name.len {
            return Err("线名越界".into());
        }
        std::str::from_utf8(bytes).map_err(|_| "线名含有无效 UTF-8".into())
    }

    pub fn base(&self) -> *const u8 {
        self.base
    }

    /// 地址是否落在本镜像内。
    pub fn contains(&self, addr: usize) -> bool {
        let lo = self.base as usize;
        addr >= lo && addr < lo + self.size
    }

    pub(crate) fn executable(&self, addr: usize) -> bool {
        let rva = addr.wrapping_sub(self.base as usize);
        self.info
            .sections
            .iter()
            .any(|s| s.protect == "r-x" && rva.wrapping_sub(s.rva as usize) < s.size as usize)
    }

    pub fn info(&self) -> &ImageInfo {
        &self.info
    }

    /// 镜像中一段内存的只读视图（用于检查工具查看机器码）。
    pub fn bytes(&self, rva: usize, len: usize) -> &[u8] {
        if rva >= self.size {
            return &[];
        }
        let len = len.min(self.size.saturating_sub(rva));
        unsafe { std::slice::from_raw_parts(self.base.add(rva), len) }
    }

    fn release(&mut self) -> bool {
        if self.registered {
            guard::unregister_image(self.base as usize);
            self.registered = false;
        }
        unsafe {
            if !self.unwind.is_null() {
                win::RtlDeleteFunctionTable(self.unwind);
                self.unwind = std::ptr::null_mut();
            }
            if !self.base.is_null() {
                let base = std::mem::replace(&mut self.base, std::ptr::null_mut());
                return win::VirtualFree(base.cast(), 0, win::MEM_RELEASE) != 0;
            }
        }
        true
    }

    /// MEM_RELEASE 的返回值对应本次映射。地址随后可能立即被其他线程复用，
    /// 再 VirtualQuery 会把新分配误判为旧镜像卸载失败。
    pub fn close(mut self) -> bool {
        self.release()
    }
}

impl Drop for MappedImage {
    fn drop(&mut self) {
        self.release();
    }
}
