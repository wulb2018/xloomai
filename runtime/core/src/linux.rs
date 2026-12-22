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
