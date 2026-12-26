//! One local SAPI invocation per process. No recording files or model credentials.
use std::{
    io::{self, Read, Write},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::JobObjects::*;

pub const MODE: &str = "--local-dictation";
const MAX_WAV: u64 = 44 + 300 * 32000;
const MAX_RESPONSE: u64 = 1024 * 1024;

pub fn worker() -> io::Result<()> {
    let mut wav = Vec::new();
    io::stdin().take(MAX_WAV + 1).read_to_end(&mut wav)?;
    // The parent only provides bytes after successful job assignment.
    let answer = x_mic::transcribe(&wav);
    serde_json::to_writer(io::stdout().lock(), &answer)?;
    Ok(())
}

fn job() -> io::Result<OwnedHandle> {
    // SAFETY: unnamed, non-inheritable job with sole ownership of the returned handle.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the typed buffer and job remain live for the synchronous call.
    if unsafe {
        SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(handle)
}

pub fn recognize(wav: Vec<u8>, cancel: &Receiver<bool>) -> Result<String, String> {
    let limit = Duration::from_secs(25 + wav.len() as u64 / 16000);
    supervise(wav, cancel, limit).map_err(|e| format!("本机听写失败：{e}"))?
}

fn supervise(
    wav: Vec<u8>,
    cancel: &Receiver<bool>,
    limit: Duration,
) -> io::Result<Result<String, String>> {
    let deadline = Instant::now() + limit;
    let group = job()?;
    let mut child = Command::new(std::env::current_exe()?)
        .arg(MODE)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x08000000)
        .spawn()?;
    // SAFETY: both handles are owned here. A failed assignment never receives audio.
    if unsafe { AssignProcessToJobObject(group.as_raw_handle(), child.as_raw_handle()) } == 0 {
        let err = io::Error::last_os_error();
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    // Neither a full request pipe nor a blocked recognizer can prevent cancellation.
    let transfer = thread::Builder::new().spawn(move || -> io::Result<_> {
        input.write_all(&wav)?;
        drop(input);
        let mut data = Vec::new();
        output.take(MAX_RESPONSE + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_RESPONSE {
            return Err(io::Error::other("听写结果过长"));
        }
        Ok(data)
    });
    let result = (|| {
        if let Err(e) = &transfer {
            return Err(io::Error::other(e.to_string()));
        }
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "本机听写超时"));
            }
            match cancel.recv_timeout(left.min(Duration::from_millis(25))) {
                Ok(true) | Err(RecvTimeoutError::Timeout) => {}
                _ => return Err(io::Error::new(io::ErrorKind::Interrupted, "听写已取消")),
            }
            if let Some(status) = child.try_wait()? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(io::Error::other("听写进程异常退出"))
                };
            }
        }
    })();
    drop(group);
    let waited = child.wait();
    let bytes = transfer?
        .join()
        .map_err(|_| io::Error::other("听写通信中断"))?;
    result?;
    waited?;
    Ok(serde_json::from_slice(&bytes?)?)
}
