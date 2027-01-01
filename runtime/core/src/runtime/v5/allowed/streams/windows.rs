use super::*;
use std::{
    ffi::c_void,
    io::{Read, Write},
    os::windows::io::AsRawHandle,
    thread,
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetConsoleMode(h: *mut c_void, mode: *mut u32) -> i32;
    fn SetConsoleMode(h: *mut c_void, mode: u32) -> i32;
    fn GetFileType(h: *mut c_void) -> u32;
    fn GetConsoleScreenBufferInfo(h: *mut c_void, out: *mut i16) -> i32;
    fn CancelSynchronousIo(thread: *mut c_void) -> i32;
    fn GetCurrentThreadId() -> u32;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> *mut c_void;
}
/// 宿主自己的标准输入输出，各复制一份。没有接上的为空。
pub(super) fn standard() -> Console {
    use std::os::windows::io::{AsHandle, BorrowedHandle};
    let copy = |h: BorrowedHandle<'_>| h.try_clone_to_owned().ok().map(File::from);
    Console {
        input: copy(io::stdin().as_handle()),
        output: copy(io::stdout().as_handle()),
        diagnostic: copy(io::stderr().as_handle()),
    }
}
/// 让终端认 ANSI 控制序列。只动原来没有打开的。
pub(super) struct Ansi(Vec<(File, u32)>);
impl Ansi {
    pub fn enable() -> Self {
        let ports = standard();
        let found = [ports.output, ports.diagnostic].into_iter().flatten();
        Self(
            found
                .filter_map(|f| {
                    let mode = get(&f).ok().filter(|m| m & 4 == 0)?;
                    set(&f, mode | 4).ok()?;
                    Some((f, mode))
                })
                .collect(),
        )
    }
    pub fn restore(&mut self) {
        for (f, mode) in self.0.drain(..) {
            let _ = set(&f, mode);
        }
    }
}
fn get(f: &File) -> io::Result<u32> {
    let mut v = 0;
    // SAFETY: live console handle, writable DWORD.
    if unsafe { GetConsoleMode(f.as_raw_handle(), &mut v) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(v)
}
fn set(f: &File, v: u32) -> io::Result<()> {
    // SAFETY: f retains its handle.
    if unsafe { SetConsoleMode(f.as_raw_handle(), v) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
pub(super) fn info(f: &File) -> io::Result<Option<Option<(u64, u64)>>> {
    let h = f.as_raw_handle();
    // SAFETY: file holds this handle.
    match unsafe { GetFileType(h) } {
        1 | 3 => return Ok(None),
        2 => {
            get(f)?;
        }
        _ => return Err(io::Error::last_os_error()),
    }
    // CONSOLE_SCREEN_BUFFER_INFO has eleven 16-bit fields. Input has no
    // screen buffer and must not implicitly access a different output.
    let mut fields = [0i16; 11];
    if unsafe { GetConsoleScreenBufferInfo(h, fields.as_mut_ptr()) } == 0 {
        return Ok(Some(None));
    }
    let width = i32::from(fields[7]) - i32::from(fields[5]) + 1;
    let height = i32::from(fields[8]) - i32::from(fields[6]) + 1;
    Ok(Some(
        (width > 0 && height > 0).then_some((width as u64, height as u64)),
    ))
}

pub(super) fn transfer(
    mut f: &File,
    read: bool,
    mode: usize,
    data: &mut [u8],
    stop: &Stop,
) -> (io::Result<usize>, Option<io::Error>) {
    let mut saved = None;
    let result = (|| {
        if mode != 0 {
            let old = get(f)?;
            saved = Some(old);
            // Echo only, or echo + line + processed input.
            set(f, old & if mode == 1 { !4 } else { !7 })?;
        }
        thread::scope(|scope| {
            // Use a dedicated thread. Cancellation cannot accidentally hit
            // the next task on a reused blocking pool thread.
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let job = thread::Builder::new().spawn_scoped(scope, move || {
                use std::os::windows::io::{FromRawHandle, OwnedHandle};
                // SAFETY: acquire a private handle for CancelSynchronousIo while this thread is alive.
                let raw = unsafe { OpenThread(1, 0, GetCurrentThreadId()) };
                if raw.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
                tx.send(handle)
                    .map_err(|_| io::Error::other("the cancel channel is closed"))?;
                if stop.stopped() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                if read {
                    f.read(data)
                } else {
                    f.write(data)
                }
            })?;
            let handle = rx.recv().ok();
            while !job.is_finished() {
                if stop.stopped() {
                    // SAFETY: the thread handle remains valid through join.
                    if let Some(h) = &handle {
                        unsafe {
                            CancelSynchronousIo(h.as_raw_handle());
                        }
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
            job.join()
                .map_err(|_| io::Error::other("the standard stream thread failed"))?
        })
    })();
    (result, saved.and_then(|v| set(f, v).err()))
}
