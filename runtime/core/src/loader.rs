//! 线镜像的两种加载方式。
//!
//! - [`LoaderKind::Mapped`]（默认）：自研映射器，见 [`crate::mapper`]；
//! - [`LoaderKind::System`]：系统加载器 LoadLibraryW / FreeLibrary，保留作对照，只有 Windows 上有。
//!   `.xs` 是 PE 镜像，Linux 的 dlopen 不认识，选用它会在织入时报错。
//!
//! 系统加载器这一路的策略：
//! - 先把 DLL 复制到运行时私有的影子目录再加载，源文件可以随时重新编译（热替换的前提）；
//! - 卸载后用 GetModuleHandleW 核实镜像确实解除了映射，而不是"以为卸掉了"。

use crate::mapper::MappedImage;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::UNIX_EPOCH;
use x_abi::StrandDesc;

#[cfg(windows)]
#[path = "loader/windows.rs"]
mod system;
#[cfg(target_os = "linux")]
#[path = "loader/linux.rs"]
mod system;

pub use system::{is_mapped, Library};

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
            Image::System(l) => addr.wrapping_sub(l.base()) < l.size(),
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
            return Err("the image descriptor table is out of bounds or misaligned".into());
        }
        Ok(std::slice::from_raw_parts(p, len))
    }

    pub(crate) fn text(&self, s: x_abi::XStr) -> Result<String, String> {
        let bytes = unsafe { self.table(s.ptr, s.len)? };
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| "the image descriptor has invalid UTF-8".into())
    }

    pub fn base(&self) -> usize {
        match self {
            Image::Mapped(m) => m.base() as usize,
            Image::System(l) => l.base(),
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

static SHADOW_SEQ: AtomicUsize = AtomicUsize::new(0);

/// 影子目录：每个运行时一份，析构时删除（镜像若仍被映射，删除会失败）。
pub struct ShadowDir {
    dir: PathBuf,
    created: AtomicBool,
}

impl ShadowDir {
    pub fn new() -> Result<ShadowDir, String> {
        let seq = SHADOW_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("xrt-{}-{seq}", std::process::id()));
        Ok(ShadowDir {
            dir,
            created: AtomicBool::new(false),
        })
    }

    /// 把源镜像复制进影子目录。文件名带上源文件指纹：内容不变就复用，重新编译后得到新路径。
    pub fn stage(&self, src: &Path) -> Result<PathBuf, String> {
        let meta = std::fs::metadata(src)
            .map_err(|e| format!("cannot find strand {}: {e}", src.display()))?;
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
            std::fs::create_dir_all(&self.dir)
                .map_err(|e| format!("cannot create the shadow directory: {e}"))?;
            self.created.store(true, Ordering::Relaxed);
            std::fs::copy(src, &dst).map_err(|e| format!("cannot copy the strand: {e}"))?;
        }
        Ok(dst)
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for ShadowDir {
    fn drop(&mut self) {
        if self.created.load(Ordering::Relaxed) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}
