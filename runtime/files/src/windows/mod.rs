//! 每一段都用 `NtCreateFile` 相对于上一段的句柄打开。`OBJ_DONT_REPARSE` 让系统遇到链接就停。
use super::{Cause, Domain, Fault, Info, Legacy, Res};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{Owned, PWSTR};
use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::*;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
use windows::Win32::Security::Authorization::{GetSecurityInfo, SetSecurityInfo, SE_FILE_OBJECT};
use windows::Win32::Security::ACE_HEADER;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::IO_STATUS_BLOCK;
use windows_sys::Win32::{Security as security, Storage::FileSystem as fs};
mod trash;

pub(super) const DOMAIN: Domain = Domain::Win32;

const SHARE: FILE_SHARE_MODE =
    FILE_SHARE_MODE(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0);
const LOOK: FILE_ACCESS_RIGHTS = FILE_ACCESS_RIGHTS(FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0);
const ENTER: FILE_ACCESS_RIGHTS =
    FILE_ACCESS_RIGHTS(LOOK.0 | FILE_LIST_DIRECTORY.0 | FILE_TRAVERSE.0);
/// `FileRenameInformationEx` 的选项。
const REPLACE: u32 = 1;
const POSIX: u32 = 2;

/// 系统认为是不是同一个名字。
pub fn same(a: &str, b: &str) -> bool {
    let [a, b] = [a, b].map(|s| s.encode_utf16().collect::<Vec<_>>());
    unsafe { CompareStringOrdinal(&a, &b, true) == CSTR_EQUAL }
}

/// 去掉 `\\?\`，给人看，也给别的程序用。
pub fn shown(path: &Path) -> String {
    let path = path.to_str().unwrap_or_default();
    match path.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => rest.into(),
        },
        None => path.into(),
    }
}

pub fn fault(e: &io::Error) -> Option<Legacy> {
    Some(match WIN32_ERROR(e.raw_os_error()? as u32) {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Legacy::Missing,
        ERROR_ACCESS_DENIED | ERROR_WRITE_PROTECT => Legacy::Denied,
        ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION => Legacy::Busy,
        _ => return None,
    })
}

fn check(status: NTSTATUS) -> Res<()> {
    let kind = match status {
        s if s.is_ok() => return Ok(()),
        STATUS_OBJECT_NAME_NOT_FOUND | STATUS_OBJECT_PATH_NOT_FOUND | STATUS_NO_SUCH_FILE => {
            Legacy::Missing
        }
        STATUS_OBJECT_NAME_COLLISION => Legacy::Exists,
        STATUS_OBJECT_NAME_INVALID | STATUS_OBJECT_PATH_SYNTAX_BAD | STATUS_NAME_TOO_LONG => {
            Legacy::BadName
        }
        STATUS_FILE_IS_A_DIRECTORY | STATUS_NOT_A_DIRECTORY => Legacy::WrongKind,
        STATUS_REPARSE_POINT_ENCOUNTERED
        | STATUS_STOPPED_ON_SYMLINK
        | STATUS_IO_REPARSE_TAG_NOT_HANDLED
        | STATUS_ACCESS_DENIED
        | STATUS_CANNOT_DELETE
        | STATUS_MEDIA_WRITE_PROTECTED => Legacy::Denied,
        STATUS_SHARING_VIOLATION
        | STATUS_FILE_LOCK_CONFLICT
        | STATUS_USER_MAPPED_FILE
        | STATUS_DELETE_PENDING => Legacy::Busy,
        s => {
            let code = unsafe { RtlNtStatusToDosError(s) };
            // 只为兼容分支和旧消息做转换，结构化码保留转换前的 NTSTATUS。
            let e = io::Error::from_raw_os_error(code as i32);
            fault(&e).unwrap_or(Legacy::Io(e))
        }
    };
    let cause = Cause::system(kind.reason(), Domain::NtStatus, status.0 as u32);
    Err(Fault { kind, cause })
}

fn raw(file: &impl AsRawHandle) -> HANDLE {
    HANDLE(file.as_raw_handle())
}
fn last() -> Fault {
    io::Error::last_os_error().into()
}

fn info(file: &impl AsRawHandle) -> Res<(Info, BY_HANDLE_FILE_INFORMATION)> {
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    // 直接读取 BOOL，失败后立刻取码，避免绑定先转换成 HRESULT。
    if unsafe { fs::GetFileInformationByHandle(raw(file).0, (&raw mut i).cast()) } == 0 {
        return Err(last());
    }
    let join = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
    let time = i.ftLastWriteTime;
    let kind = i.dwFileAttributes;
    let size = join(i.nFileSizeHigh, i.nFileSizeLow);
    let time = join(time.dwHighDateTime, time.dwLowDateTime);
    Ok((describe(kind, size, time as i64), i))
}
fn describe(attributes: u32, size: u64, time: i64) -> Info {
    /// 1601 年到 1970 年，单位是 100 纳秒。
    const EPOCH: i64 = 116_444_736_000_000_000;
    Info {
        is_folder: attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
        size,
        modified: time.saturating_sub(EPOCH).saturating_mul(100),
    }
}

struct Opening {
    access: FILE_ACCESS_RIGHTS,
    share: FILE_SHARE_MODE,
    how: NTCREATEFILE_CREATE_DISPOSITION,
    options: NTCREATEFILE_CREATE_OPTIONS,
}

/// 一个打开着的文件夹。
pub struct Dir(OwnedHandle);

impl Dir {
    pub(crate) fn pinned(f: File) -> Self {
        Self(f.into())
    }
    pub fn root(path: &Path) -> Res<Self> {
        let gone = |why: String| Legacy::Failed(format!("granted folder {} {why}", shown(path)));
        let dir = OpenOptions::new()
            .access_mode(ENTER.0)
            .share_mode(SHARE.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(path);
        let dir = Self(
            dir.map_err(|e| {
                let kind = gone(format!("cannot be opened: {e}"));
                Fault::from(e).remap(kind)
            })?
            .into(),
        );
        // 放行以后它上面的某一段可能被换成了链接。
        match dir.path() {
            Ok(real) if real == path => Ok(dir),
            Ok(_) => Err(Fault::moved(gone("has moved".into()))),
            Err(e) => Err(e.remap(gone("has moved".into()))),
        }
    }
    fn path(&self) -> Res<PathBuf> {
        let mut name = vec![0; 512];
        loop {
            let n =
                unsafe { GetFinalPathNameByHandleW(raw(&self.0), &mut name, FILE_NAME_NORMALIZED) };
            match n as usize {
                0 => return Err(last()),
                n if n > name.len() => name.resize(n, 0),
                n => {
                    let name = String::from_utf16(&name[..n]);
                    return Ok(name.map_err(|_| Fault::library(Legacy::BadName))?.into());
                }
            }
        }
    }

    fn open(&self, name: &str, o: Opening) -> Res<OwnedHandle> {
        let mut wide: Vec<u16> = name.encode_utf16().collect();
        let len = u16::try_from(wide.len() * 2).map_err(|_| Fault::library(Legacy::BadName))?;
        let name = UNICODE_STRING {
            Length: len,
            MaximumLength: len,
            Buffer: PWSTR(wide.as_mut_ptr()),
        };
        let object = OBJECT_ATTRIBUTES {
            Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: raw(&self.0),
            ObjectName: &name,
            Attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
            ..Default::default()
        };
        let mut handle = HANDLE::default();
        let mut io = IO_STATUS_BLOCK::default();
        check(unsafe {
            NtCreateFile(
                &mut handle,
                o.access | SYNCHRONIZE,
                &object,
                &mut io,
                None,
                FILE_ATTRIBUTE_NORMAL,
                o.share,
                o.how,
                o.options | FILE_SYNCHRONOUS_IO_NONALERT,
                None,
                0,
            )
        })?;
        Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
    }
    fn existing(&self, name: &str, access: FILE_ACCESS_RIGHTS) -> Res<OwnedHandle> {
        let o = Opening {
            access,
            share: SHARE,
            how: FILE_OPEN,
            options: Default::default(),
        };
        self.open(name, o)
    }

    fn folder(&self, name: &str, how: NTCREATEFILE_CREATE_DISPOSITION) -> Res<Self> {
        let o = Opening {
            access: ENTER,
            share: SHARE,
            how,
            options: FILE_DIRECTORY_FILE,
        };
        self.open(name, o).map(Self)
    }
    pub fn enter(&self, name: &str) -> Res<Self> {
        self.folder(name, FILE_OPEN)
    }
    pub fn make(&self, name: &str) -> Res<Self> {
        self.folder(name, FILE_OPEN_IF).map_err(|e| match e {
            e if matches!(e.kind, Legacy::Exists) => e.remap(Legacy::WrongKind),
            e => e,
        })
    }

    pub fn itself(&self) -> Res<Info> {
        Ok(info(&self.0)?.0)
    }
    pub fn info(&self, name: &str) -> Res<Info> {
        Ok(info(&self.existing(name, LOOK)?)?.0)
    }

    /// 每一项调用一次 `each`，它返回 `false` 时不再往下看。链接不算。
    pub fn list(&self, mut each: impl FnMut(&str, Info) -> bool) -> Res<()> {
        let mut buffer = vec![0u64; 8192];
        let mut class = FileFullDirectoryRestartInfo;
        loop {
            let size = (buffer.len() * 8) as u32;
            let at = buffer.as_mut_ptr().cast();
            let more =
                unsafe { fs::GetFileInformationByHandleEx(raw(&self.0).0, class.0, at, size) };
            if more == 0 {
                let e = io::Error::last_os_error();
                return match WIN32_ERROR(e.raw_os_error().unwrap_or_default() as u32) {
                    ERROR_NO_MORE_FILES => Ok(()),
                    _ => Err(e.into()),
                };
            }
            class = FileFullDirectoryInfo;
            let mut at = buffer.as_ptr().cast::<u8>();
            loop {
                // 系统按这个结构写好了整块，每一项都对齐到 8。
                let (item, name) = unsafe {
                    let item = &*at.cast::<FILE_FULL_DIR_INFO>();
                    let len = item.FileNameLength as usize / 2;
                    (
                        item,
                        std::slice::from_raw_parts(item.FileName.as_ptr(), len),
                    )
                };
                // 有链接时，`EaSize` 是它的种类。网盘的占位文件也有种类，但不通向别处。
                let link = item.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
                    && item.EaSize & 0x2000_0000 != 0;
                // 系统放的，例如 desktop.ini。
                let system = FILE_ATTRIBUTE_SYSTEM.0 | FILE_ATTRIBUTE_HIDDEN.0;
                if let (false, false, Ok(name)) = (
                    link,
                    item.FileAttributes & system == system,
                    String::from_utf16(name),
                ) {
                    let size = item.EndOfFile as u64;
                    let info = describe(item.FileAttributes, size, item.LastWriteTime);
                    if name != "." && name != ".." && !each(&name, info) {
                        return Ok(());
                    }
                }
                if item.NextEntryOffset == 0 {
                    break;
                }
                at = unsafe { at.add(item.NextEntryOffset as usize) };
            }
        }
    }

    fn file(
        &self,
        name: &str,
        access: FILE_ACCESS_RIGHTS,
        how: NTCREATEFILE_CREATE_DISPOSITION,
    ) -> Res<File> {
        let o = Opening {
            access,
            share: SHARE,
            how,
            options: FILE_NON_DIRECTORY_FILE,
        };
        match self.open(name, o) {
            // 目录联接也是“不是文件”，分开说。
            Err(e) if matches!(e.kind, Legacy::WrongKind) => self.info(name).and(Err(e)),
            file => file.map(File::from),
        }
    }
    pub fn read(&self, name: &str) -> Res<File> {
        self.file(name, FILE_GENERIC_READ, FILE_OPEN)
    }
    pub fn append(&self, name: &str) -> Res<File> {
        self.file(name, FILE_APPEND_DATA, FILE_OPEN_IF)
    }

    /// 写在旁边，刷到磁盘，再换掉原来的。
    pub fn write(&self, name: &str, data: &[u8]) -> Res<()> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // 先看原来的能不能改，别的程序是不是正在用。
        let old = super::retry(|| {
            let access = FILE_WRITE_DATA | READ_CONTROL | LOOK;
            match self.existing(name, access) {
                Ok(old) => Ok(Some(old)),
                Err(e) if matches!(e.kind, Legacy::Missing) => Ok(None),
                Err(e) => Err(e),
            }
        })?;
        if old
            .as_ref()
            .is_some_and(|f| info(f).is_ok_and(|(i, _)| i.is_folder))
        {
            return Err(Fault::library(Legacy::WrongKind));
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let o = Opening {
            access: FILE_GENERIC_WRITE | DELETE | READ_CONTROL | WRITE_DAC | LOOK,
            share: FILE_SHARE_READ,
            how: FILE_CREATE,
            options: FILE_NON_DIRECTORY_FILE,
        };
        let new = self.open(&format!(".x-{}-{id}.tmp", std::process::id()), o)?;
        let mut new = File::from(new);
        let done = (|| {
            new.write_all(data)?;
            if let Some(old) = old {
                copy_settings(&old, &new)?;
            }
            new.sync_all()?;
            super::retry(|| self.move_here(&new, name, true))
        })();
        if done.is_err() {
            let gone = FILE_DISPOSITION_INFO { DeleteFile: true };
            let size = size_of_val(&gone) as u32;
            let at = (&raw const gone).cast();
            let _ = unsafe { SetFileInformationByHandle(raw(&new), FileDispositionInfo, at, size) };
        }
        done
    }

    pub fn rename(&self, name: &str, into: &Dir, new: &str) -> Res<()> {
        // 改名跟随句柄。若共享 DELETE，两个进程可先后移动同一对象，都报告成功。
        // 从打开源到改名结束只共享读写，遇到占用由上层按原名重新打开。
        let source = Opening {
            access: DELETE | LOOK,
            share: FILE_SHARE_READ | FILE_SHARE_WRITE,
            how: FILE_OPEN,
            options: Default::default(),
        };
        let file = self.open(name, source)?;
        into.move_here(&file, new, false)
    }
    /// 把打开着的 `file` 移到这个文件夹里。
    fn move_here(&self, file: &impl AsRawHandle, name: &str, replace: bool) -> Res<()> {
        let name: Vec<u16> = name.encode_utf16().collect();
        let at = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
        let size = (at + name.len() * 2).max(size_of::<FILE_RENAME_INFORMATION>());
        let mut buffer = vec![0u64; size.div_ceil(8) + 1];
        let to = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
        let go = |to: *mut FILE_RENAME_INFORMATION, class| {
            let mut io = IO_STATUS_BLOCK::default();
            unsafe { NtSetInformationFile(raw(file), &mut io, to.cast(), size as u32, class) }
        };
        let status = unsafe {
            (*to).RootDirectory = raw(&self.0);
            (*to).FileNameLength = name.len() as u32 * 2;
            let text = to.cast::<u8>().add(at).cast::<u16>();
            text.copy_from_nonoverlapping(name.as_ptr(), name.len());
            // 新的办法能换掉别人正开着读的文件，不是每种磁盘都支持。
            (*to).Anonymous.Flags = REPLACE | POSIX;
            let new = replace.then(|| go(to, FileRenameInformationEx));
            match new {
                None
                | Some(
                    STATUS_INVALID_PARAMETER
                    | STATUS_NOT_SUPPORTED
                    | STATUS_INVALID_INFO_CLASS
                    | STATUS_INVALID_DEVICE_REQUEST,
                ) => {
                    (*to).Anonymous.Flags = 0;
                    (*to).Anonymous.ReplaceIfExists = replace;
                    go(to, FileRenameInformation)
                }
                Some(s) => s,
            }
        };
        match check(status) {
            // 打开时已经看过权限，这时不让，是有别的程序开着它或者它里面的东西。
            Err(e) if matches!(e.kind, Legacy::Denied) => Err(e.remap(Legacy::Busy)),
            done => done,
        }
    }

    pub fn trash(&self, name: &str) -> Res<()> {
        // 开着、又不让别人改名，它和上面的每一段就都换不掉，下面才能放心地用路径。
        let o = Opening {
            access: ENTER,
            share: FILE_SHARE_READ | FILE_SHARE_WRITE,
            how: FILE_OPEN,
            options: FILE_DIRECTORY_FILE,
        };
        let held = Self(self.open("", o)?);
        let path = held.path()?.join(name);
        trash::put(&shown(&path))
    }
}

/// 新文件沿用原来的属性、建立的时间和单独设过的权限。
fn copy_settings(old: &OwnedHandle, new: &File) -> Res<()> {
    let (_, i) = info(old)?;
    let keep = FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED;
    let basic = FILE_BASIC_INFO {
        CreationTime: i64::from(i.ftCreationTime.dwHighDateTime) << 32
            | i64::from(i.ftCreationTime.dwLowDateTime),
        FileAttributes: i.dwFileAttributes & keep.0 | FILE_ATTRIBUTE_ARCHIVE.0,
        ..Default::default()
    };
    unsafe {
        let size = size_of_val(&basic) as u32;
        let at = (&raw const basic).cast();
        if fs::SetFileInformationByHandle(raw(new).0, FileBasicInfo.0, at, size) == 0 {
            return Err(last());
        }

        let mut list: *mut ACL = std::ptr::null_mut();
        let mut all = PSECURITY_DESCRIPTOR::default();
        let what = DACL_SECURITY_INFORMATION;
        let got = GetSecurityInfo(
            raw(old),
            SE_FILE_OBJECT,
            what,
            None,
            None,
            Some(&mut list),
            None,
            Some(&mut all),
        );
        // FAT 之类的磁盘没有权限。
        if got.is_err() || list.is_null() {
            return Ok(());
        }
        let all = Owned::new(HLOCAL(all.0));
        let (mut control, mut revision) = (0, 0);
        let whole = PSECURITY_DESCRIPTOR(all.0);
        if security::GetSecurityDescriptorControl(whole.0, &mut control, &mut revision) == 0 {
            return Err(last());
        }
        let alone = control & SE_DACL_PROTECTED.0 != 0;
        let mut own = alone;
        for i in 0..u32::from((*list).AceCount) {
            let mut ace = std::ptr::null_mut();
            if security::GetAce(list.cast(), i, &mut ace) == 0 {
                return Err(last());
            }
            let flags = u32::from((*ace.cast::<ACE_HEADER>()).AceFlags);
            own |= flags & INHERITED_ACE.0 == 0;
        }
        if own {
            let how = match alone {
                true => PROTECTED_DACL_SECURITY_INFORMATION,
                false => UNPROTECTED_DACL_SECURITY_INFORMATION,
            };
            let done = SetSecurityInfo(
                raw(new),
                SE_FILE_OBJECT,
                what | how,
                None,
                None,
                Some(list),
                None,
            );
            done.ok().map_err(|e| {
                Fault::from(io::Error::from_raw_os_error(done.0 as i32)).remap(Legacy::Failed(
                    format!("cannot keep the old permissions: {}", e.message()),
                ))
            })?;
        }
    }
    Ok(())
}
