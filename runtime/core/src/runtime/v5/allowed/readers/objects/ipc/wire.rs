use super::*;

#[cfg(target_os = "linux")]
pub(super) const BACKEND: usize = 1;
#[cfg(target_os = "linux")]
pub(super) type Wire = std::os::unix::net::UnixStream;
#[cfg(target_os = "linux")]
pub(super) fn pair() -> ResultIo<(Wire, Wire, Vec<u8>)> {
    use std::os::fd::AsRawFd;
    let (a, b) = Wire::pair()?;
    // Both endpoints originate here. Verify kernel credentials before publication.
    let uid = unsafe { libc::geteuid() };
    for s in [&a, &b] {
        s.set_nonblocking(true)?;
        let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
        let mut n = std::mem::size_of_val(&cred) as libc::socklen_t;
        if unsafe {
            libc::getsockopt(
                s.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &mut n,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        if n as usize != std::mem::size_of_val(&cred)
            || cred.uid != uid
            || cred.pid as u32 != std::process::id()
        {
            return Err(denied());
        }
    }
    Ok((a, b, uid.to_le_bytes().to_vec()))
}
#[cfg(windows)]
pub(super) const BACKEND: usize = 0;
#[cfg(windows)]
pub(super) struct Wire(std::fs::File);
#[cfg(windows)]
impl Read for Wire {
    fn read(&mut self, b: &mut [u8]) -> ResultIo<usize> {
        use std::{os::windows::io::AsRawHandle, ptr::null_mut};
        use windows_sys::Win32::System::Pipes::PeekNamedPipe;
        // On a connected PIPE_NOWAIT handle, an empty read can succeed with
        // zero bytes. Only a disconnected pipe signals end of stream.
        let mut available = 0;
        if unsafe {
            PeekNamedPipe(
                self.0.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            )
        } == 0
        {
            let e = io::Error::last_os_error();
            return if e.kind() == io::ErrorKind::BrokenPipe {
                Ok(0)
            } else {
                Err(e)
            };
        }
        if available == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        match self.0.read(b) {
            Err(e) if e.raw_os_error() == Some(232) => Err(io::ErrorKind::WouldBlock.into()),
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(0),
            r => r,
        }
    }
}
#[cfg(windows)]
impl Write for Wire {
    fn write(&mut self, b: &[u8]) -> ResultIo<usize> {
        match self.0.write(b) {
            Ok(0) => Err(io::ErrorKind::WouldBlock.into()),
            r => r,
        }
    }
    fn flush(&mut self) -> ResultIo<()> {
        Ok(())
    }
}
#[cfg(windows)]
pub(super) fn pair() -> ResultIo<(Wire, Wire, Vec<u8>)> {
    use std::os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    };
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Security::*,
        Storage::FileSystem::{
            FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
            SECURITY_SQOS_PRESENT,
        },
        System::{Pipes::*, Threading::*},
    };
    let pid = std::process::id();
    let path = format!(r"\\.\pipe\xloom-local-{}-{}", pid, serial());
    let wide: Vec<_> = path.encode_utf16().chain([0]).collect();
    // A single local instance, owned at both ends. A racing opener makes our own
    // client open fail. Never accept another client's pipe or a pre-existing name.
    let raw = unsafe {
        CreateNamedPipeW(
            wide.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65536,
            65536,
            0,
            std::ptr::null(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let server = unsafe { std::fs::File::from_raw_handle(raw) };
    let client = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT)
        .open(path)?;
    let mut from = 0;
    let mut to = 0;
    let mode = PIPE_NOWAIT;
    unsafe {
        if SetNamedPipeHandleState(
            client.as_raw_handle(),
            &mode,
            std::ptr::null(),
            std::ptr::null(),
        ) == 0
            || GetNamedPipeClientProcessId(raw, &mut from) == 0
            || GetNamedPipeServerProcessId(client.as_raw_handle(), &mut to) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if from != pid || to != pid {
            return Err(denied());
        }
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut buf = [0usize; 128];
        let mut len = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(&buf) as u32,
            &mut len,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        // TOKEN_USER and its SID are owned by buf until the copy completes.
        let sid = (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let principal =
            std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize).to_vec();
        Ok((Wire(client), Wire(server), principal))
    }
}
