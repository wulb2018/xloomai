//! 镜像映射用到的 Linux 接口。与 `win.rs` 提供同一组函数，由 `lib.rs` 按平台选用。

use std::ffi::c_void;

/// 一段镜像内存的访问权限。没有"可写又可执行"这一种。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Protect {
    Read,
    Write,
    Execute,
}

/// 申请一块清零、可读写的地址空间。失败时返回空指针。
pub fn map(size: usize) -> *mut u8 {
    let p = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if p == libc::MAP_FAILED {
        std::ptr::null_mut()
    } else {
        p.cast()
    }
}

/// # Safety
/// 整个区间必须属于同一次 [`map`]。
pub unsafe fn protect(p: *mut u8, len: usize, how: Protect) -> bool {
    let prot = match how {
        Protect::Read => libc::PROT_READ,
        Protect::Write => libc::PROT_READ | libc::PROT_WRITE,
        Protect::Execute => libc::PROT_READ | libc::PROT_EXEC,
    };
    libc::mprotect(p.cast(), len, prot) == 0
}

/// 归还 [`map`] 得到的整块地址空间，返回系统是否确认。
///
/// # Safety
/// `p` 和 `size` 必须与 [`map`] 时相同，之后不能再访问这块内存。
pub unsafe fn unmap(p: *mut u8, size: usize) -> bool {
    libc::munmap(p.cast(), size) == 0
}

/// x86-64 的指令缓存与内存一致，写完代码不需要刷新。
pub fn flush_code(_p: *mut u8, _size: usize) {}

/// PE 的展开表只有 Windows 认识。线不展开栈，Linux 上不登记也不影响运行。
///
/// # Safety
/// 不访问参数，签名与 Windows 相同。
pub unsafe fn add_unwind(_table: *mut c_void, _count: u32, _base: u64) -> bool {
    true
}

/// # Safety
/// 不访问参数，签名与 Windows 相同。
pub unsafe fn remove_unwind(_table: *mut c_void) {}

/// 本进程独占、已写过的内存，含换出的部分，对应 Windows 的私有提交内存。
pub fn private_bytes() -> usize {
    let Ok(text) = std::fs::read_to_string("/proc/self/smaps_rollup") else {
        return 0;
    };
    text.lines()
        .filter(|l| l.starts_with("Private_Dirty:") || l.starts_with("Swap:"))
        .filter_map(|l| l.split_whitespace().nth(1)?.parse::<usize>().ok())
        .sum::<usize>()
        * 1024
}

/// 一个子进程和它启动的全部进程。它自成一个进程组。
pub struct Tree(libc::pid_t);

impl Tree {
    pub fn prepare(cmd: &mut std::process::Command) {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
        // 宿主意外退出时，它也跟着结束。
        // SAFETY: prctl 可以在 fork 之后、exec 之前调用。
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
    }
    pub fn adopt(child: &std::process::Child) -> std::io::Result<Self> {
        Ok(Self(child.id() as _))
    }
    pub fn kill(&self) {
        // SAFETY: 组长还没有回收，所以这个编号不会是别人的。
        unsafe { libc::killpg(self.0, libc::SIGKILL) };
    }
    /// 子进程结束了没有。先结束组里剩下的，再回收组长。
    pub fn settle(
        &self,
        child: &mut std::process::Child,
    ) -> std::io::Result<Option<std::process::ExitStatus>> {
        // SAFETY: info 在调用期间有效，WNOWAIT 不回收。
        let exited = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            let how = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
            if libc::waitid(libc::P_PID, self.0 as _, &mut info, how) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            info.si_pid() != 0
        };
        if !exited {
            return Ok(None);
        }
        self.kill();
        child.wait().map(Some)
    }
}
