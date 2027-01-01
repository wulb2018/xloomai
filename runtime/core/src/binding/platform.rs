//! 仅按已核对的目标装载。名称由生成物固定，解析失败不尝试别的库。
use super::*;
use std::ffi::CStr;

pub(super) struct Library(*mut c_void);

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(file: *const u16, reserved: *mut c_void, flags: u32) -> *mut c_void;
}

pub(super) fn open(path: &Path) -> std::io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    if path.symlink_metadata()?.file_type().is_symlink() {
        return Err(std::io::Error::other(
            "the library path cannot be a symbolic link",
        ));
    }
    options.open(path)
}

impl Library {
    pub(super) fn load(_file: &File, _path: &Path) -> Result<Self, String> {
        #[cfg(windows)]
        let module = {
            use std::os::windows::ffi::OsStrExt;
            let wide: Vec<_> = _path.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: 只读句柄拒绝写入与删除，绝对路径和尾零有效，限制依赖搜索目录。
            unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 0x800) }
        };
        #[cfg(unix)]
        let module = {
            use std::os::fd::AsRawFd;
            let path = CString::new(format!("/proc/self/fd/{}", _file.as_raw_fd())).unwrap();
            // SAFETY: 直接引用已核对的打开文件。加载器及时解析引用且不全局发布符号。
            unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) }
        };
        if module.is_null() {
            return Err("cannot load the binding library".into());
        }
        Ok(Self(module))
    }

    pub(super) fn symbol(&self, name: &CStr) -> Result<*mut c_void, String> {
        // SAFETY: 库仍被持有且符号名以零结尾。
        #[cfg(unix)]
        let address = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        #[cfg(windows)]
        let address = unsafe { crate::win::GetProcAddress(self.0, name.as_ptr().cast()) };
        if address.is_null() {
            return Err(format!("the binding library has no symbol {name:?}"));
        }
        Ok(address)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: 该句柄对应一次成功装载，调用返回后只释放一次。
        unsafe {
            #[cfg(unix)]
            libc::dlclose(self.0);
            #[cfg(windows)]
            crate::win::FreeLibrary(self.0);
        }
    }
}
