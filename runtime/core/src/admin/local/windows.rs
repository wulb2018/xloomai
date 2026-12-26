use super::*;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::ptr::{null, null_mut};
use windows_sys::{
    core::w,
    Win32::{
        Storage::FileSystem::*,
        System::{EventLog::*, Registry::*, Services::*},
    },
};

pub struct PrivateBytes;
impl Backend for PrivateBytes {
    fn source(&self) -> Source {
        Source::Counter
    }
    fn metrics(&self) -> io::Result<Metrics> {
        let n = crate::os::private_bytes();
        if n == 0 {
            return Err(unsupported());
        }
        Ok(Metrics {
            status: Status::Running,
            memory: Some(n as u64),
            ..Default::default()
        })
    }
}

/// A fixed nonsecret HKLM value. A deleted key is never reopened by name.
pub struct WindowsEdition(usize);
impl WindowsEdition {
    pub fn open() -> io::Result<Self> {
        let mut key = null_mut();
        let result = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
                0,
                KEY_QUERY_VALUE,
                &mut key,
            )
        };
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result as i32));
        }
        Ok(Self(key as usize))
    }
}
impl Drop for WindowsEdition {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0 as HKEY);
        }
    }
}
impl Backend for WindowsEdition {
    fn source(&self) -> Source {
        Source::Registry
    }
    fn state(&self) -> io::Result<(i64, Value)> {
        let mut data = [0u16; 256];
        let mut n = size_of_val(&data) as u32;
        let code = unsafe {
            RegGetValueW(
                self.0 as HKEY,
                null(),
                w!("ProductName"),
                RRF_RT_REG_SZ,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut n,
            )
        };
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        let len = data.iter().position(|v| *v == 0).ok_or_else(invalid)?;
        Ok((
            0,
            Value::Setting(
                String::from_utf16(&data[..len])
                    .map_err(|_| invalid())?
                    .into_bytes(),
            ),
        ))
    }
}

pub struct FolderAttribute {
    file: File,
    revision: Mutex<(i64, i64)>,
    writable: bool,
}
impl FolderAttribute {
    /// Pin a directory chosen by the host. Expose just its archive bit.
    pub fn open(dir: PathBuf, writable: bool) -> io::Result<Self> {
        if !dir.is_absolute() {
            return Err(denied());
        }
        for p in dir.ancestors() {
            plain(p, true)?;
        }
        let access = FILE_READ_ATTRIBUTES | if writable { FILE_WRITE_ATTRIBUTES } else { 0 };
        let file = File::options()
            .access_mode(access)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(dir)?;
        let info = Self::info(&file)?;
        Ok(Self {
            file,
            revision: Mutex::new((0, info.ChangeTime)),
            writable,
        })
    }
    fn info(file: &File) -> io::Result<FILE_BASIC_INFO> {
        let mut info = FILE_BASIC_INFO::default();
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        if info.FileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)
            != FILE_ATTRIBUTE_DIRECTORY
        {
            return Err(denied());
        }
        Ok(info)
    }
    fn value(info: &FILE_BASIC_INFO) -> Value {
        Value::Attribute((info.FileAttributes & FILE_ATTRIBUTE_ARCHIVE) as i64)
    }
}
impl Backend for FolderAttribute {
    fn source(&self) -> Source {
        Source::KnownFolder
    }
    fn state(&self) -> io::Result<(i64, Value)> {
        let r = self.revision.lock().map_err(|_| invalid())?;
        let info = Self::info(&self.file)?;
        if info.ChangeTime != r.1 {
            return Err(invalid());
        }
        Ok((r.0, Self::value(&info)))
    }
    fn commit(&self, c: &Change) -> io::Result<()> {
        let mut r = self.revision.lock().map_err(|_| invalid())?;
        let info = Self::info(&self.file)?;
        let Value::Attribute(n) = c.desired else {
            return Err(denied());
        };
        if !self.writable
            || c.before.revision != r.0
            || info.ChangeTime != r.1
            || Self::value(&info) != c.before.value
            || !(n == 0 || n == FILE_ATTRIBUTE_ARCHIVE as i64)
        {
            return Err(denied());
        }
        let update = FILE_BASIC_INFO {
            FileAttributes: (info.FileAttributes & !FILE_ATTRIBUTE_ARCHIVE) | n as u32,
            ..Default::default()
        };
        if unsafe {
            SetFileInformationByHandle(
                self.file.as_raw_handle(),
                FileBasicInfo,
                (&raw const update).cast(),
                size_of_val(&update) as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let now = Self::info(&self.file)?;
        if Self::value(&now) != c.desired {
            return Err(invalid());
        }
        *r = (r.0.checked_add(1).ok_or_else(invalid)?, now.ChangeTime);
        Ok(())
    }
}

pub struct ServiceStatus(usize);
impl ServiceStatus {
    pub fn open(name: &str) -> io::Result<Self> {
        if name.is_empty() || name.len() > 200 || name.contains(['\0', '/', '\\']) {
            return Err(denied());
        }
        let name: Vec<_> = name.encode_utf16().chain([0]).collect();
        unsafe {
            let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
            if scm.is_null() {
                return Err(io::Error::last_os_error());
            }
            let service = OpenServiceW(scm, name.as_ptr(), SERVICE_QUERY_STATUS);
            let error = io::Error::last_os_error();
            CloseServiceHandle(scm);
            if service.is_null() {
                return Err(error);
            }
            Ok(Self(service as usize))
        }
    }
}
impl Drop for ServiceStatus {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0 as SC_HANDLE);
        }
    }
}
impl Backend for ServiceStatus {
    fn source(&self) -> Source {
        Source::Service
    }
    fn metrics(&self) -> io::Result<Metrics> {
        let mut s = SERVICE_STATUS::default();
        if unsafe { QueryServiceStatus(self.0 as SC_HANDLE, &mut s) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let status = match s.dwCurrentState {
            SERVICE_START_PENDING => Status::Starting,
            SERVICE_STOP_PENDING => Status::Stopping,
            SERVICE_RUNNING => Status::Running,
            SERVICE_STOPPED if s.dwWin32ExitCode != 0 => Status::Failed,
            SERVICE_STOPPED => Status::Stopped,
            _ => Status::Unknown,
        };
        Ok(Metrics {
            status,
            ..Default::default()
        })
    }
}

struct Startup;
impl Backend for Startup {
    fn source(&self) -> Source {
        Source::EventLog
    }
    fn metrics(&self) -> io::Result<Metrics> {
        Ok(Metrics::default())
    }
}
/// Snapshot of service startup markers, no message text or event properties.
pub fn startup_events(object: i64, account: i64) -> io::Result<Arc<View>> {
    let view = View::new(object, account, Arc::new(Startup))?;
    let query = unsafe {
        EvtQuery(
            0,
            w!("System"),
            w!("*[System[Provider[@Name='EventLog'] and (EventID=6005)]]"),
            EvtQueryChannelPath | EvtQueryReverseDirection,
        )
    };
    if query == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut count = 0;
    let result = loop {
        let mut event = 0;
        let mut n = 0;
        if unsafe { EvtNext(query, 1, &mut event, 250, 0, &mut n) } == 0 {
            let e = io::Error::last_os_error();
            break if e.raw_os_error() == Some(259) {
                Ok(())
            } else {
                Err(e)
            };
        }
        unsafe {
            EvtClose(event);
        }
        count += 1;
        if count == 128 {
            break Ok(());
        }
    };
    unsafe {
        EvtClose(query);
    }
    result?;
    for _ in 0..count {
        view.publish(id()?, None, Activity::Startup, Some(6005))?;
    }
    Ok(view)
}
