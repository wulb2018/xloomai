//! A host-granted directory. Never lend a replacement at the same path.
use super::{platform::Library, *};
use std::io;
#[cfg(unix)]
use std::os::unix::{
    fs::OpenOptionsExt,
    io::{AsRawFd, FromRawFd},
};
#[cfg(windows)]
use std::os::windows::{
    fs::OpenOptionsExt,
    io::{AsRawHandle, FromRawHandle},
};

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandleEx(
        file: *mut c_void,
        class: i32,
        out: *mut c_void,
        size: u32,
    ) -> i32;
    fn CreateEventW(attrs: *const c_void, manual: i32, set: i32, name: *const u16) -> *mut c_void;
    fn SetEvent(event: *mut c_void) -> i32;
}

pub(super) struct Directory(File, #[cfg(windows)] PathBuf);
#[cfg(windows)]
fn identity(file: &File) -> io::Result<[u64; 3]> {
    // FILE_ID_INFO: volume serial and a 128-bit ID. Compare while both handles are live.
    let mut info = [0u64; 3];
    // SAFETY: FileIdInfo, aligned writable storage of exactly 24 bytes.
    if unsafe {
        GetFileInformationByHandleEx(file.as_raw_handle(), 18, info.as_mut_ptr().cast(), 24)
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if info[1..] == [0, 0] {
        return Err(io::Error::other("the directory has no file id"));
    }
    Ok(info)
}
pub(crate) struct Cancel(File);

impl Directory {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(io::Error::other(
                "expected the absolute path of a granted directory",
            ));
        }
        let mut opts = File::options();
        #[cfg(windows)]
        opts.access_mode(0x81)
            .share_mode(7)
            .custom_flags(0x02000000 | 0x00200000 | 0x40000000);
        #[cfg(unix)]
        opts.read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW);
        let file = opts.open(path)?;
        let meta = file.metadata()?;
        if !meta.is_dir() || meta.is_symlink() {
            return Err(io::Error::other("invalid directory type"));
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(io::Error::other("cannot watch a reparse point"));
            }
        }
        Ok(Self(
            file,
            #[cfg(windows)]
            path.to_owned(),
        ))
    }

    fn borrow(&self) -> io::Result<File> {
        #[cfg(windows)]
        {
            let file = Self::open(&self.1)?.0;
            if identity(&file)? != identity(&self.0)? {
                return Err(io::Error::other("the granted directory was replaced"));
            }
            Ok(file)
        }
        #[cfg(unix)]
        self.0.try_clone()
    }
}

impl Cancel {
    pub(crate) fn new() -> io::Result<Self> {
        #[cfg(windows)]
        {
            // SAFETY: unnamed manual-reset event, default security attributes.
            let h = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(unsafe { File::from_raw_handle(h) }))
        }
        #[cfg(unix)]
        {
            // SAFETY: eventfd returns a new descriptor owned here.
            let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(unsafe { File::from_raw_fd(fd) }))
        }
    }
    pub(crate) fn signal(&self) {
        #[cfg(windows)]
        // SAFETY: the event is live throughout this call.
        unsafe {
            SetEvent(self.0.as_raw_handle());
        }
        #[cfg(unix)]
        {
            let _ = (&self.0).write_all(&1u64.to_ne_bytes());
        }
    }
}

type SetScope = unsafe extern "C" fn(isize, isize) -> i32;
pub(super) struct Loan<'a> {
    _library: &'a Library,
    _file: File,
    _cancel: &'a Cancel,
    set: SetScope,
}

impl<'a> Loan<'a> {
    pub(super) fn enter(
        lib: &'a Library,
        root: &Directory,
        cancel: &'a Cancel,
    ) -> Result<Self, String> {
        let file = root.borrow().map_err(|e| e.to_string())?;
        // SAFETY: the reviewed directory profile requires this exact private ABI.
        let set: SetScope = unsafe { std::mem::transmute(lib.symbol(c"x_directory_scope_v1")?) };
        #[cfg(unix)]
        let pair = (file.as_raw_fd() as isize, cancel.0.as_raw_fd() as isize);
        #[cfg(windows)]
        let pair = (
            file.as_raw_handle() as isize,
            cancel.0.as_raw_handle() as isize,
        );
        if unsafe { set(pair.0, pair.1) } != 1 {
            return Err("the directory is already borrowed".into());
        }
        Ok(Self {
            _library: lib,
            _file: file,
            _cancel: cancel,
            set,
        })
    }
}
impl Drop for Loan<'_> {
    fn drop(&mut self) {
        // SAFETY: still on the synchronous calling thread, before library unload.
        unsafe {
            (self.set)(-1, -1);
        }
    }
}
