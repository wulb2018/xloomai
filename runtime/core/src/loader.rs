//! 线镜像的两种加载方式。
//!
//! - [`LoaderKind::Mapped`]（默认）：自研映射器，见 [`crate::mapper`]；
//! - [`LoaderKind::System`]：系统加载器 LoadLibraryW / FreeLibrary，保留作对照。
//!
//! 系统加载器这一路的策略：
//! - 先把 DLL 复制到运行时私有的影子目录再加载，源文件可以随时重新编译（热替换的前提）；
//! - 卸载后用 GetModuleHandleW 核实镜像确实解除了映射，而不是"以为卸掉了"。

use crate::mapper::MappedImage;
use crate::{guard, win};
use std::collections::hash_map::DefaultHasher;
use std::ffi::c_void;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::UNIX_EPOCH;
use x_abi::{StrandDesc, ABI_VERSION, ENTRY_SYMBOL};

/// 用哪种方式把线镜像放进进程。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderKind {
    Mapped,
    System,
}

/// 一个已映射的线镜像。
pub enum Image {
    Mapped(MappedImage),
    System(Library),
}

impl Image {
    pub fn desc(&self) -> Result<*const StrandDesc, String> {
        match self {
            Image::Mapped(m) => Ok(m.desc()),
            Image::System(l) => l.desc(),
        }
    }

    /// 地址是否落在本镜像内（两种加载器均支持）。
    pub fn contains(&self, addr: usize) -> bool {
        match self {
            Image::Mapped(m) => m.contains(addr),
            Image::System(l) => addr.wrapping_sub(l.handle as usize) < l.size,
        }
    }

    pub(crate) fn owns_code(&self, addr: usize) -> bool {
        match self {
            Image::Mapped(m) => m.executable(addr),
            Image::System(_) => self.contains(addr),
        }
    }

    /// 描述符中的静态数据必须完整落在本镜像内。空表允许空指针。
    /// # Safety
    /// T 只用于 ABI 元数据，检查范围后，字节必须可作为只读 T 访问。
    pub(crate) unsafe fn table<T>(&self, p: *const T, len: usize) -> Result<&[T], String> {
        if len == 0 {
            return Ok(&[]);
        }
        let end = std::mem::size_of::<T>()
            .checked_mul(len)
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| (p as usize).checked_add(n));
        if !p.is_aligned() || !self.contains(p as usize) || !end.is_some_and(|a| self.contains(a)) {
            return Err("镜像描述表越界或未对齐".into());
        }
        Ok(std::slice::from_raw_parts(p, len))
    }

    pub(crate) fn text(&self, s: x_abi::XStr) -> Result<String, String> {
        let bytes = unsafe { self.table(s.ptr, s.len)? };
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| "镜像描述含有无效 UTF-8".into())
    }

    pub fn base(&self) -> usize {
        match self {
            Image::Mapped(m) => m.base() as usize,
            Image::System(l) => l.handle as usize,
        }
    }

    /// 卸载镜像，返回它是否确实已从进程中移除。
    pub fn close(self) -> bool {
        match self {
            Image::Mapped(m) => m.close(),
            Image::System(l) => l.close(),
        }
    }
}

pub struct Library {
    handle: *mut c_void,
    path: PathBuf,
    size: usize,
    registered: bool,
}

impl Library {
    pub fn open(path: &Path) -> Result<Library, String> {
        let handle = unsafe { win::LoadLibraryW(win::wide(path).as_ptr()) };
        if handle.is_null() {
            let code = unsafe { win::GetLastError() };
            return Err(format!("加载 {} 失败（Win32 错误 {code}）", path.display()));
        }
        // 系统已校验 PE 头，从可选头读取 SizeOfImage。
        let base = handle as usize;
        let size = unsafe {
            let nt = base + (*((base + 0x3C) as *const u32)) as usize;
            *((nt + 24 + 56) as *const u32) as usize
        };
        Ok(Library {
            handle,
            path: path.to_path_buf(),
            size,
            registered: false,
        })
    }

    pub(crate) fn open_strand(path: &Path) -> Result<Self, String> {
        let mut lib = Self::open(path)?;
        let base = lib.handle as usize;
        guard::register_image(base, base + lib.size)?;
        lib.registered = true;
        Ok(lib)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 读取线描述。返回的指针只在镜像仍映射期间有效。
    pub fn desc(&self) -> Result<*const StrandDesc, String> {
        let sym = unsafe { win::GetProcAddress(self.handle, ENTRY_SYMBOL.as_ptr()) };
        if sym.is_null() {
            return Err(format!(
                "{} 没有导出 x_strand_v0，不是 X 线",
                self.path.display()
            ));
        }
        let entry: extern "win64" fn() -> *const StrandDesc = unsafe { std::mem::transmute(sym) };
        let desc =
            guard::call(|| entry()).map_err(|e| format!("x_strand_v0 出故障：{}", e.describe()))?;
        let base = self.handle as usize;
        if !desc.is_aligned()
            || (desc as usize).wrapping_sub(base)
                > self.size.saturating_sub(std::mem::size_of::<StrandDesc>())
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
        if version >= x_abi::v5::VERSION
            && (desc as usize)
                .wrapping_sub(base)
                .checked_add(std::mem::size_of::<x_abi::v5::Descriptor>())
                .is_none_or(|end| end > self.size)
        {
            return Err("ABI v5/v6 描述符超出镜像".into());
        }
        let activate = unsafe { std::ptr::addr_of!((*desc).activate).cast::<usize>().read() };
        if activate.wrapping_sub(base) >= self.size {
            return Err("织入函数不在镜像内".into());
        }
        Ok(desc)
    }

    /// 卸载镜像，返回它是否真的解除了映射。
    pub fn close(self) -> bool {
        let path = self.path.clone();
        drop(self);
        !is_mapped(&path)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        if self.registered {
            guard::unregister_image(self.handle as usize);
        }
        unsafe { win::FreeLibrary(self.handle) };
    }
}

/// 某个路径的镜像当前是否仍映射在本进程里。
pub fn is_mapped(path: &Path) -> bool {
    !unsafe { win::GetModuleHandleW(win::wide(path).as_ptr()) }.is_null()
}

static SHADOW_SEQ: AtomicUsize = AtomicUsize::new(0);

/// 影子目录：每个运行时一份，析构时删除（镜像若仍被映射，删除会失败）。
pub struct ShadowDir {
    dir: PathBuf,
}

impl ShadowDir {
    pub fn new() -> Result<ShadowDir, String> {
        let seq = SHADOW_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("xrt-{}-{seq}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建影子目录失败：{e}"))?;
        Ok(ShadowDir { dir })
    }

    /// 把源镜像复制进影子目录。文件名带上源文件指纹：内容不变就复用，重新编译后得到新路径。
    pub fn stage(&self, src: &Path) -> Result<PathBuf, String> {
        let meta =
            std::fs::metadata(src).map_err(|e| format!("找不到线 {}：{e}", src.display()))?;
        let mut h = DefaultHasher::new();
        src.hash(&mut h);
        meta.len().hash(&mut h);
        if let Ok(t) = meta.modified() {
            t.duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
                .hash(&mut h);
        }
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("strand");
        let dst = self.dir.join(format!("{stem}-{:016x}.dll", h.finish()));
        if !dst.exists() {
            std::fs::copy(src, &dst).map_err(|e| format!("复制线失败：{e}"))?;
        }
        Ok(dst)
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for ShadowDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
