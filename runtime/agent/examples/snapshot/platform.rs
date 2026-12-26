//! Limit the dedicated process before reading inputs or loading the extension.
use std::{io, path::Path};

const MEMORY: usize = 1024 << 20;

#[cfg(target_os = "linux")]
pub fn limit() -> io::Result<()> {
    unsafe {
        // Avoid a separate virtual heap reservation per scheduler worker.
        if libc::mallopt(libc::M_ARENA_MAX, 2) == 0 {
            return Err(io::Error::other("unable to bound glibc arenas"));
        }
        let mut r = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        if libc::getrlimit(libc::RLIMIT_AS, &mut r) != 0 {
            return Err(io::Error::last_os_error());
        }
        r.rlim_cur = r.rlim_cur.min(MEMORY as u64);
        r.rlim_max = r.rlim_cur;
        if libc::setrlimit(libc::RLIMIT_AS, &r) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn limit() -> io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess};
    unsafe {
        let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(h);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        info.ProcessMemoryLimit = MEMORY;
        if SetInformationJobObject(
            h,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(h, GetCurrentProcess()) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

#[cfg(target_os = "linux")]
pub fn publish(temp: &Path, data: &Path) -> io::Result<()> {
    let dir = std::fs::File::open(data.parent().unwrap())?;
    std::fs::rename(temp, data)?;
    dir.sync_all().map_err(|e| {
        io::Error::other(format!(
            "replaced, durability uncertain; inspect snapshot before retry: {e}"
        ))
    })
}

#[cfg(windows)]
pub fn publish(temp: &Path, data: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    if unsafe {
        MoveFileExW(
            wide(temp).as_ptr(),
            wide(data).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
