use super::*;
use std::os::windows::{
    ffi::{OsStrExt, OsStringExt},
    fs::{MetadataExt, OpenOptionsExt},
    io::{AsRawHandle, FromRawHandle},
};
use windows::{
    core::PWSTR,
    Wdk::{Foundation::OBJECT_ATTRIBUTES, Storage::FileSystem::*},
    Win32::{Foundation::*, Storage::FileSystem::*, System::IO::IO_STATUS_BLOCK},
};
use windows_sys::Win32::Storage::FileSystem as fs;
const LOOK: u32 = 0x80;
const DIR: u32 = LOOK | 1 | 32;
const ALL: FILE_SHARE_MODE = FILE_SHARE_MODE(7);
fn raw(f: &File) -> HANDLE {
    HANDLE(f.as_raw_handle())
}
fn access(a: Access) -> u32 {
    LOOK | match a {
        Access::Read => 1,
        Access::Update => 1 | 2,
        Access::Append => 4,
    }
}
fn checked(status: NTSTATUS) -> Result<()> {
    if status.is_ok() {
        return Ok(());
    }
    Err(io::Error::from_raw_os_error(
        unsafe { RtlNtStatusToDosError(status) } as i32,
    ))
}
fn ordinary(f: File) -> Result<File> {
    if f.metadata()?.file_attributes() & 0x400 != 0 {
        return Err(deny());
    }
    Ok(f)
}
pub(super) fn root(path: &Path, single: Option<Access>) -> Result<File> {
    use std::path::{Component, Prefix};
    if !path.is_absolute()
        || !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    {
        return Err(invalid());
    }
    let f = File::options()
        .access_mode(single.map_or(DIR, access))
        .share_mode(7)
        .custom_flags(0x02000000 | 0x00200000)
        .open(path)?;
    ordinary(f)
}
pub(super) fn duplicate(file: &File, a: Access) -> Result<File> {
    // SAFETY: ReOpenFile derives an independent file pointer from this live handle.
    let h = unsafe { fs::ReOpenFile(raw(file).0, access(a), 7, 0) };
    if h as isize == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_handle(h) })
}
fn child(
    parent: &File,
    name: &OsStr,
    rights: u32,
    how: NTCREATEFILE_CREATE_DISPOSITION,
    opts: NTCREATEFILE_CREATE_OPTIONS,
) -> Result<File> {
    child_io(parent, name, rights, how, opts, true)
}
fn child_io(
    parent: &File,
    name: &OsStr,
    rights: u32,
    how: NTCREATEFILE_CREATE_DISPOSITION,
    opts: NTCREATEFILE_CREATE_OPTIONS,
    sync: bool,
) -> Result<File> {
    let mut wide: Vec<_> = name.encode_wide().collect();
    let n = u16::try_from(wide.len() * 2).map_err(|_| invalid())?;
    let name = UNICODE_STRING {
        Length: n,
        MaximumLength: n,
        Buffer: PWSTR(wide.as_mut_ptr()),
    };
    let obj = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: raw(parent),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        ..Default::default()
    };
    let mut handle = HANDLE::default();
    let mut io = IO_STATUS_BLOCK::default();
    // SAFETY: the parent is pinned, the single component is validated by Root.
    // Always open the reparse point itself; traversal additionally rejects it.
    checked(unsafe {
        NtCreateFile(
            &mut handle,
            FILE_ACCESS_RIGHTS(rights) | SYNCHRONIZE,
            &obj,
            &mut io,
            None,
            FILE_ATTRIBUTE_NORMAL,
            ALL,
            how,
            opts | FILE_OPEN_REPARSE_POINT
                | if sync {
                    FILE_SYNCHRONOUS_IO_NONALERT
                } else {
                    NTCREATEFILE_CREATE_OPTIONS(0)
                },
            None,
            0,
        )
    })?;
    Ok(unsafe { File::from_raw_handle(handle.0) })
}
pub(super) fn enter(dir: &File, s: &OsStr) -> Result<File> {
    ordinary(child(dir, s, DIR, FILE_OPEN, FILE_DIRECTORY_FILE)?)
}
pub(super) fn node(dir: &File, s: &OsStr) -> Result<File> {
    child(dir, s, LOOK, FILE_OPEN, NTCREATEFILE_CREATE_OPTIONS(0))
}
pub(super) fn identity(f: &File) -> Result<(u64, Vec<u8>)> {
    let mut info = [0u64; 3];
    if unsafe { fs::GetFileInformationByHandleEx(raw(f).0, 18, info.as_mut_ptr().cast(), 24) } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if info[1..] == [0, 0] {
        return Err(unsupported());
    }
    Ok((
        info[0],
        [info[1].to_le_bytes(), info[2].to_le_bytes()].concat(),
    ))
}
pub(super) fn open(
    dir: &File,
    name: &OsStr,
    a: Access,
    creation: Creation,
    sparse: bool,
    temp: bool,
) -> Result<File> {
    let how = match creation {
        Creation::Exclusive => FILE_CREATE,
        Creation::OpenOrCreate => FILE_OPEN_IF,
        _ => FILE_OPEN,
    };
    let rights = access(a) | if temp || sparse { DELETE.0 } else { 0 };
    let file = ordinary(child(dir, name, rights, how, FILE_NON_DIRECTORY_FILE)?)?;
    if creation == Creation::Truncate {
        file.set_len(0)?
    }
    if sparse {
        if let Err(e) = control(&file, 0x900c4, &[], &mut []) {
            let _ = dispose(&file);
            return Err(e);
        }
    }
    Ok(file)
}
pub(super) fn make(dir: &File, s: &OsStr) -> Result<()> {
    child(dir, s, DIR, FILE_CREATE, FILE_DIRECTORY_FILE)?;
    Ok(())
}
pub(super) fn entries(dir: &File) -> Result<Names> {
    let mut names = Vec::new();
    let mut buf = vec![0u64; 8192];
    let mut class = FileFullDirectoryRestartInfo;
    loop {
        let bytes = (buf.len() * 8) as u32;
        if unsafe {
            fs::GetFileInformationByHandleEx(raw(dir).0, class.0, buf.as_mut_ptr().cast(), bytes)
        } == 0
        {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(18) {
                return Ok(names);
            }
            return Err(e);
        }
        class = FileFullDirectoryInfo;
        let mut offset = 0;
        loop {
            // SAFETY: FILE_FULL_DIR_INFO from the kernel, aligned and within this batch.
            let item = unsafe {
                &*buf
                    .as_ptr()
                    .cast::<u8>()
                    .add(offset)
                    .cast::<FILE_FULL_DIR_INFO>()
            };
            let len = item.FileNameLength as usize / 2;
            let s = OsString::from_wide(unsafe {
                std::slice::from_raw_parts(item.FileName.as_ptr(), len)
            });
            if check(&s).is_ok() {
                names.push(s)
            }
            if names.len() > 16384 {
                return Err(invalid());
            }
            if item.NextEntryOffset == 0 {
                break;
            }
            offset += item.NextEntryOffset as usize;
        }
    }
}
fn editable(dir: &File, name: &OsStr, file: &File) -> Result<File> {
    let f = child(
        dir,
        name,
        DELETE.0 | LOOK,
        FILE_OPEN,
        NTCREATEFILE_CREATE_OPTIONS(0),
    )?;
    if identity(&f)? != identity(file)? {
        return Err(deny());
    }
    Ok(f)
}
fn dispose(f: &File) -> Result<()> {
    let flag = 1i32;
    if unsafe {
        fs::SetFileInformationByHandle(raw(f).0, FileDispositionInfo.0, (&raw const flag).cast(), 4)
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
pub(super) fn remove(dir: &File, s: &OsStr, file: &File) -> Result<()> {
    dispose(&editable(dir, s, file)?)
}
fn place(file: &File, to: &File, dest: &OsStr, replace: bool, link: bool) -> Result<()> {
    let name: Vec<_> = dest.encode_wide().collect();
    let at = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    let size = (at + name.len() * 2).max(size_of::<FILE_RENAME_INFORMATION>());
    let mut buf = vec![0u64; size.div_ceil(8)];
    let p = buf.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    let mut io = IO_STATUS_BLOCK::default();
    // SAFETY: FILE_LINK_INFORMATION has the same prefix as FILE_RENAME_INFORMATION.
    checked(unsafe {
        (*p).RootDirectory = raw(to);
        (*p).FileNameLength = (name.len() * 2) as u32;
        (*p).Anonymous.ReplaceIfExists = replace;
        p.cast::<u8>()
            .add(at)
            .cast::<u16>()
            .copy_from_nonoverlapping(name.as_ptr(), name.len());
        NtSetInformationFile(
            raw(file),
            &mut io,
            p.cast(),
            size as u32,
            if link {
                FileLinkInformation
            } else {
                FileRenameInformation
            },
        )
    })
}
pub(super) fn move_to(
    from: &File,
    s: &OsStr,
    file: &File,
    to: &File,
    dest: &OsStr,
    replace: bool,
) -> Result<()> {
    place(&editable(from, s, file)?, to, dest, replace, false)
}
pub(super) fn link(dir: &File, s: &OsStr, to: &File, dest: &OsStr) -> Result<()> {
    let file = ordinary(child(
        dir,
        s,
        LOOK | DELETE.0,
        FILE_OPEN,
        FILE_NON_DIRECTORY_FILE,
    )?)?;
    place(&file, to, dest, false, true)
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn DeviceIoControl(
        h: HANDLE,
        op: u32,
        src: *const core::ffi::c_void,
        n: u32,
        out: *mut core::ffi::c_void,
        cap: u32,
        got: *mut u32,
        ov: *mut core::ffi::c_void,
    ) -> i32;
}
fn control(f: &File, op: u32, input: &[u8], out: &mut [u8]) -> Result<usize> {
    let mut n = 0;
    // SAFETY: synchronous handle and exactly sized input/output slices.
    if unsafe {
        DeviceIoControl(
            raw(f),
            op,
            input.as_ptr().cast(),
            input.len() as u32,
            out.as_mut_ptr().cast(),
            out.len() as u32,
            &mut n,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(n as usize)
}
pub(super) fn read_link(dir: &File, s: &OsStr) -> Result<OsString> {
    let f = node(dir, s)?;
    let mut data = vec![0u8; 16384];
    let n = control(&f, 0x900a8, &[], &mut data)?;
    if n < 20 || data[..4] != 0xa000000cu32.to_le_bytes() {
        return Err(unsupported());
    }
    let pos = 20 + u16::from_le_bytes([data[8], data[9]]) as usize;
    let end = pos + u16::from_le_bytes([data[10], data[11]]) as usize;
    let raw = data[..n].get(pos..end).ok_or_else(invalid)?;
    Ok(OsString::from_wide(
        &raw.chunks_exact(2)
            .map(|v| u16::from_le_bytes([v[0], v[1]]))
            .collect::<Vec<_>>(),
    ))
}
pub(super) fn symbolic(target: &Path, to: &File, dest: &OsStr, directory: bool) -> Result<()> {
    let text = target
        .as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    if text.len() > 8000 {
        return Err(invalid());
    }
    let len = text.len() as u16;
    let mut buf = 0xa000000cu32.to_le_bytes().to_vec();
    for value in [16 + 2 * len, 0, 0, len, len + 2, len, 1, 0] {
        buf.extend(value.to_le_bytes());
    }
    for _ in 0..2 {
        buf.extend(&text);
        buf.extend([0, 0]);
    }
    let f = child(
        to,
        dest,
        LOOK | DELETE.0 | FILE_WRITE_ATTRIBUTES.0 | FILE_WRITE_DATA.0,
        FILE_CREATE,
        if directory {
            FILE_DIRECTORY_FILE
        } else {
            FILE_NON_DIRECTORY_FILE
        },
    )?;
    if let Err(e) = control(&f, 0x900a4, &buf, &mut []) {
        let _ = dispose(&f);
        return Err(e);
    }
    Ok(())
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetKernelObjectSecurity(
        h: HANDLE,
        info: u32,
        data: *mut u64,
        len: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetKernelObjectSecurity(h: HANDLE, info: u32, data: *const u64) -> i32;
}
#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlValidRelativeSecurityDescriptor(data: *const u64, size: u32, required: u32) -> u8;
}
pub(super) fn secure(dir: &File, s: &OsStr, write: bool) -> Result<File> {
    ordinary(child(
        dir,
        s,
        LOOK | if write { 0x40000 } else { 0x20000 },
        FILE_OPEN,
        NTCREATEFILE_CREATE_OPTIONS(0),
    )?)
}
pub(super) fn permissions(f: &File) -> Result<Vec<u8>> {
    let mut buf = vec![0u64; 16384];
    let mut size = 0;
    // SAFETY: aligned owned buffer; request only DACL_SECURITY_INFORMATION.
    if unsafe {
        GetKernelObjectSecurity(
            raw(f),
            4,
            buf.as_mut_ptr(),
            (buf.len() * 8) as u32,
            &mut size,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut bytes =
        unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), size as usize) }.to_vec();
    bytes.shrink_to_fit();
    Ok(bytes)
}
pub(super) fn set_permissions(f: &File, data: &[u8]) -> Result<()> {
    if !(20..=131072).contains(&data.len())
        || data[0] != 1
        || data[3] & 128 == 0
        || data[2] & 4 == 0
        || data[16..20] == [0; 4]
    {
        return Err(invalid());
    }
    let mut buf = vec![0u64; data.len().div_ceil(8)];
    // SAFETY: align before validation, supply actual byte count. No pointers are
    // taken from the input. Only apply DACL after kernel-format validation.
    unsafe {
        buf.as_mut_ptr()
            .cast::<u8>()
            .copy_from_nonoverlapping(data.as_ptr(), data.len());
        if RtlValidRelativeSecurityDescriptor(buf.as_ptr(), data.len() as u32, 4) == 0 {
            return Err(invalid());
        }
        if SetKernelObjectSecurity(raw(f), 4, buf.as_ptr()) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
use super::watch::Batch;
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

// Both allocations stay at fixed addresses until completion. The dedicated
// asynchronous handle has at most one outstanding request, without an APC.
pub(super) struct Events {
    handle: File,
    state: Box<OVERLAPPED>,
    buffer: Box<[u32; 8192]>,
    armed: bool,
}
// SAFETY: exclusive ownership transfers with Events. The null event and
// unused OVERLAPPED pointer do not refer to thread-local state.
unsafe impl Send for Events {}
impl Events {
    pub(super) fn new(dir: &File) -> Result<Self> {
        let handle = child_io(
            dir,
            OsStr::new(""),
            DIR,
            FILE_OPEN,
            FILE_DIRECTORY_FILE,
            false,
        )?;
        if identity(&handle)? != identity(dir)? {
            return Err(deny());
        }
        let mut events = Self {
            handle,
            state: Box::default(),
            buffer: Box::new([0; 8192]),
            armed: false,
        };
        events.arm()?;
        Ok(events)
    }
    fn arm(&mut self) -> Result<()> {
        *self.state = OVERLAPPED::default();
        let result = unsafe {
            fs::ReadDirectoryChangesW(
                raw(&self.handle).0,
                self.buffer.as_mut_ptr().cast(),
                32768,
                0,
                0x15f,
                std::ptr::null_mut(),
                &mut *self.state,
                None,
            )
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        self.armed = true;
        Ok(())
    }
    pub(super) fn poll(&mut self) -> Result<Batch> {
        let mut size = 0;
        if unsafe { GetOverlappedResult(raw(&self.handle).0, &*self.state, &mut size, 0) } == 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(996) {
                return Ok(Batch::Empty);
            }
            self.armed = false;
            if e.raw_os_error() != Some(1022) {
                return Ok(Batch::Invalid);
            }
            size = 0;
        }
        self.armed = false;
        let mut batch = Batch::Lost;
        let mut count = 0;
        let mut pos = 0;
        while pos + 12 <= size as usize {
            let next = self.buffer[pos / 4] as usize;
            let len = self.buffer[pos / 4 + 2] as usize;
            if len > size as usize - pos - 12 {
                break;
            }
            count += 1;
            if next == 0 {
                batch = Batch::Count(count);
                break;
            }
            if !next.is_multiple_of(4) || next < 12 + len {
                break;
            }
            pos += next;
        }
        self.arm()?;
        Ok(batch)
    }
}
impl Drop for Events {
    fn drop(&mut self) {
        if self.armed {
            let mut size = 0;
            unsafe {
                CancelIoEx(raw(&self.handle).0, &*self.state);
                GetOverlappedResult(raw(&self.handle).0, &*self.state, &mut size, 1);
            }
        }
    }
}
