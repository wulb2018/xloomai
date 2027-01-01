use super::*;
use std::{
    io::{Read, Write},
    os::fd::AsRawFd,
};

/// 宿主自己的标准输入输出，各复制一份。
pub(super) fn standard() -> Console {
    use std::os::fd::{AsFd, BorrowedFd};
    let copy = |fd: BorrowedFd<'_>| fd.try_clone_to_owned().ok().map(File::from);
    Console {
        input: copy(io::stdin().as_fd()),
        output: copy(io::stdout().as_fd()),
        diagnostic: copy(io::stderr().as_fd()),
    }
}
/// 终端本来就认 ANSI 控制序列。
pub(super) struct Ansi;
impl Ansi {
    pub fn enable() -> Self {
        Self
    }
    pub fn restore(&mut self) {}
}
fn attrs(fd: i32) -> io::Result<libc::termios> {
    let mut attrs = std::mem::MaybeUninit::uninit();
    // SAFETY: tcgetattr initializes this termios on success.
    if unsafe { libc::tcgetattr(fd, attrs.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { attrs.assume_init() })
}
pub(super) fn info(file: &File) -> io::Result<Option<Option<(u64, u64)>>> {
    let fd = file.as_raw_fd();
    match attrs(fd) {
        Ok(_) => {}
        Err(e) if e.raw_os_error() == Some(libc::ENOTTY) => return Ok(None),
        Err(e) => return Err(e),
    }
    // SAFETY: file owns fd and the ioctl fills a winsize.
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    if unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut size) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Some(
        (size.ws_col > 0 && size.ws_row > 0).then_some((size.ws_col.into(), size.ws_row.into())),
    ))
}

fn set(fd: i32, value: &libc::termios) -> io::Result<()> {
    // SAFETY: original settings came from this descriptor.
    if unsafe { libc::tcsetattr(fd, libc::TCSANOW, value) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
fn flags(fd: i32, bits: i32) -> io::Result<()> {
    // SAFETY: file retains fd for the complete exclusive operation.
    if unsafe { libc::fcntl(fd, libc::F_SETFL, bits) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
pub(super) fn transfer(
    mut file: &File,
    read: bool,
    mode: usize,
    data: &mut [u8],
    stop: &Stop,
) -> (io::Result<usize>, Option<io::Error>) {
    let fd = file.as_raw_fd();
    let mut saved = None;
    let mut old_flags = None;
    let result = (|| {
        if mode != 0 {
            let original = attrs(fd)?;
            let mut changed = original;
            if mode == 1 {
                changed.c_lflag &= !(libc::ECHO | libc::ECHONL)
            } else {
                // SAFETY: initialized local copy.
                unsafe { libc::cfmakeraw(&mut changed) };
            }
            saved = Some(original);
            set(fd, &changed)?;
        }
        // SAFETY: this endpoint is exclusively owned for the grant.
        let old = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if old < 0 {
            return Err(io::Error::last_os_error());
        }
        if old & libc::O_NONBLOCK == 0 {
            flags(fd, old | libc::O_NONBLOCK)?;
            old_flags = Some(old);
        }
        let mut poll = libc::pollfd {
            fd,
            events: if read { libc::POLLIN } else { libc::POLLOUT },
            revents: 0,
        };
        loop {
            if stop.stopped() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            // SAFETY: one live descriptor, one writable pollfd.
            let n = unsafe { libc::poll(&mut poll, 1, 20) };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            if n == 0 || stop.stopped() {
                continue;
            }
            match if read {
                file.read(data)
            } else {
                file.write(data)
            } {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue
                }
                result => return result,
            }
        }
    })();
    let reset = old_flags.and_then(|v| flags(fd, v).err());
    let restore = saved.and_then(|a| set(fd, &a).err());
    (result, restore.or(reset))
}
