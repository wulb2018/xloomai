//! Linux 没有能加载 PE 镜像的系统加载器。保留同名的类型和函数，打开时报错。

use std::convert::Infallible;
use std::path::Path;
use x_abi::StrandDesc;

const UNSUPPORTED: &str =
    "the system loader is only available on Windows; use the default mapper on Linux";

/// 这个类型在 Linux 上没有值：打开总是失败。
pub struct Library(Infallible);

impl Library {
    pub fn open(path: &Path) -> Result<Library, String> {
        Err(format!("cannot load {}: {UNSUPPORTED}", path.display()))
    }

    pub(crate) fn open_strand(path: &Path) -> Result<Library, String> {
        Self::open(path)
    }

    pub(super) fn base(&self) -> usize {
        match self.0 {}
    }

    pub(super) fn size(&self) -> usize {
        match self.0 {}
    }

    pub fn path(&self) -> &Path {
        match self.0 {}
    }

    pub fn desc(&self) -> Result<*const StrandDesc, String> {
        match self.0 {}
    }

    pub fn close(self) -> bool {
        match self.0 {}
    }
}

/// 系统加载器在 Linux 上打不开镜像，所以也不会有镜像由它映射着。
pub fn is_mapped(_path: &Path) -> bool {
    false
}
