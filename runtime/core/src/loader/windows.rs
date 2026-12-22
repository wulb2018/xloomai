//! 系统加载器对照：LoadLibraryW / FreeLibrary。

use crate::{guard, win};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use x_abi::{StrandDesc, ABI_VERSION, ENTRY_SYMBOL};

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

    pub(super) fn base(&self) -> usize {
        self.handle as usize
    }

    pub(super) fn size(&self) -> usize {
        self.size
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
