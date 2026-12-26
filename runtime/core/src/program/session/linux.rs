use super::*;
use crate::os::Tree;
use std::{
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::process::CommandExt,
    },
    process::{Child, Command, Stdio},
};
pub(super) struct Process {
    child: Child,
    tree: Option<Tree>,
    master: Option<File>,
    finished: bool,
    pub input: Option<File>,
    pub output: [Option<File>; 2],
}
pub(super) fn same(a: &OsString, b: &OsString) -> bool {
    a == b
}
pub(super) fn eof(e: &io::Error, terminal: bool) -> bool {
    terminal && e.raw_os_error() == Some(libc::EIO)
}
pub(super) fn cancel_read(_: &thread::JoinHandle<()>) {}
pub(super) fn write(f: &mut File, b: &[u8], _: &Mutex<State>) -> io::Result<usize> {
    f.write(b)
}
fn check(n: i32) -> io::Result<i32> {
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(n)
    }
}
fn nonblock(f: &File) -> io::Result<()> {
    let fd = f.as_raw_fd();
    unsafe {
        let flags = check(libc::fcntl(fd, libc::F_GETFL))?;
        check(libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK))?;
    }
    Ok(())
}
fn window((columns, rows): Size) -> libc::winsize {
    libc::winsize {
        ws_col: columns,
        ws_row: rows,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}
fn pty(size: Size) -> io::Result<(File, File)> {
    // All descriptors are close-on-exec from creation, including on a concurrent spawn.
    use std::os::unix::fs::OpenOptionsExt;
    let master = File::options()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open("/dev/ptmx")?;
    let fd = master.as_raw_fd();
    let slave = unsafe {
        check(libc::grantpt(fd))?;
        check(libc::unlockpt(fd))?;
        check(libc::ioctl(fd, libc::TIOCSWINSZ, &window(size)))?;
        let peer = check(libc::ioctl(
            fd,
            libc::TIOCGPTPEER,
            libc::O_CLOEXEC | libc::O_NOCTTY | libc::O_RDWR,
        ))?;
        File::from_raw_fd(peer)
    };
    Ok((master, slave))
}
fn file(p: impl Into<OwnedFd>) -> File {
    File::from(p.into())
}
impl Process {
    pub fn start(program: &Path, dir: &Path, r: &Request) -> Result<Self, Box<Detail>> {
        let fail = |e: io::Error| Detail::before(Stage::Start, Cause::io(&e));
        let mut cmd = Command::new(program);
        cmd.env_clear().args(&r.args).current_dir(dir);
        for (k, v) in &r.env {
            if let Some(v) = v {
                cmd.env(k, v);
            }
        }
        let mut master = None;
        if let Some(size) = r.terminal {
            let (m, s) = pty(size).map_err(fail)?;
            cmd.stdin(s.try_clone().map_err(fail)?)
                .stdout(s.try_clone().map_err(fail)?)
                .stderr(s);
            master = Some(m);
            // SAFETY: only system calls before exec. The slave is fd 0.
            unsafe {
                cmd.pre_exec(|| {
                    check(libc::setsid())?;
                    check(libc::ioctl(0, libc::TIOCSCTTY, 0))?;
                    check(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL))?;
                    Ok(())
                });
            }
        } else {
            cmd.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            Tree::prepare(&mut cmd);
        }
        // SAFETY: mark inherited host descriptors close-on-exec without
        // touching the parent's descriptor table or the three standard fds.
        unsafe {
            cmd.pre_exec(|| {
                check(libc::syscall(
                    libc::SYS_close_range,
                    3u32,
                    u32::MAX,
                    libc::CLOSE_RANGE_CLOEXEC,
                ) as i32)?;
                Ok(())
            });
        }
        let child = cmd.spawn().map_err(fail)?;
        let mut p = Self {
            child,
            tree: None,
            master,
            finished: false,
            input: None,
            output: [None, None],
        };
        let setup = (|| -> io::Result<()> {
            if r.mode == 1 {
                p.tree = Some(Tree::adopt(&p.child)?)
            }
            if let Some(m) = &p.master {
                p.input = Some(m.try_clone()?);
                p.output[0] = Some(m.try_clone()?);
            } else {
                p.input = p.child.stdin.take().map(file);
                p.output = [
                    p.child.stdout.take().map(file),
                    p.child.stderr.take().map(file),
                ];
            }
            for f in p.input.iter().chain(p.output.iter().flatten()) {
                nonblock(f)?
            }
            Ok(())
        })();
        if let Err(e) = setup {
            let mut d = Detail::before(Stage::Adopt, Cause::io(&e));
            d.started = Some(true);
            d.exit = p.kill_wait();
            return Err(Box::new(d));
        }
        Ok(p)
    }
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    pub fn poll(&mut self) -> io::Result<Option<Option<Exit>>> {
        let status = if let Some(t) = &self.tree {
            t.settle(&mut self.child)?
        } else {
            self.child.try_wait()?
        };
        self.finished = status.is_some();
        Ok(status.map(Exit::observed))
    }
    pub fn kill_wait(&mut self) -> Option<Exit> {
        if self.finished {
            return None;
        }
        if let Some(t) = &self.tree {
            t.kill()
        } else {
            let _ = self.child.kill();
        }
        self.finished = true;
        self.child.wait().ok().and_then(Exit::observed)
    }
    pub fn resize(&self, size: Size) -> io::Result<()> {
        let fd = self.master.as_ref().ok_or_else(bad)?.as_raw_fd();
        check(unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &window(size)) })?;
        Ok(())
    }
    pub fn signal(&mut self, n: u32, group: bool) -> io::Result<()> {
        if group && self.tree.is_none() {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let signal = match n {
            0 => libc::SIGINT,
            1 => libc::SIGTERM,
            2 => libc::SIGSTOP,
            3 => libc::SIGCONT,
            _ => return Err(bad()),
        };
        let pid = self.pid() as i32;
        // No competing waiter: the supervisor retains this child's identity until reap.
        check(unsafe { libc::kill(if group { -pid } else { pid }, signal) })?;
        Ok(())
    }
    pub fn finish(&mut self) {
        self.master.take();
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        if !self.finished {
            self.kill_wait();
        }
    }
}
