//! 用到的少量 Win32 API（只依赖 kernel32，不引第三方 crate）。

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

#[repr(C)]
#[derive(Default)]
pub struct ProcessMemoryCountersEx {
    pub cb: u32,
    pub page_fault_count: u32,
    pub peak_working_set_size: usize,
    pub working_set_size: usize,
    pub quota_peak_paged_pool_usage: usize,
    pub quota_paged_pool_usage: usize,
    pub quota_peak_non_paged_pool_usage: usize,
    pub quota_non_paged_pool_usage: usize,
    pub pagefile_usage: usize,
    pub peak_pagefile_usage: usize,
    pub private_usage: usize,
}

pub const MEM_COMMIT: u32 = 0x1000;
pub const MEM_RESERVE: u32 = 0x2000;
pub const MEM_RELEASE: u32 = 0x8000;
pub const PAGE_READONLY: u32 = 0x02;
pub const PAGE_READWRITE: u32 = 0x04;
pub const PAGE_EXECUTE_READ: u32 = 0x20;
pub const PAGE_GUARD: u32 = 0x100;
pub const PAGE_SIZE: usize = 0x1000;

#[repr(C)]
#[derive(Default)]
pub struct MemoryBasicInformation {
    pub base_address: usize,
    pub allocation_base: usize,
    pub allocation_protect: u32,
    pub partition_id: u16,
    pub region_size: usize,
    pub state: u32,
    pub protect: u32,
    pub kind: u32,
}

#[repr(C)]
pub struct ExceptionPointers {
    pub record: *mut u8,
    pub context: *mut u8,
}

#[link(name = "kernel32")]
extern "system" {
    pub fn LoadLibraryW(name: *const u16) -> *mut c_void;
    pub fn FreeLibrary(module: *mut c_void) -> i32;
    pub fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    pub fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    pub fn GetLastError() -> u32;
    pub fn GetCurrentProcess() -> *mut c_void;
    pub fn VirtualAlloc(addr: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    pub fn VirtualFree(addr: *mut c_void, size: usize, kind: u32) -> i32;
    pub fn VirtualProtect(addr: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
    pub fn VirtualQuery(
        addr: *const c_void,
        info: *mut MemoryBasicInformation,
        len: usize,
    ) -> usize;
    pub fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize);
    pub fn SetThreadStackGuarantee(size: *mut u32) -> i32;
    pub fn FlushInstructionCache(process: *mut c_void, addr: *const c_void, size: usize) -> i32;
    pub fn RtlAddFunctionTable(table: *mut c_void, count: u32, base: u64) -> u8;
    pub fn RtlDeleteFunctionTable(table: *mut c_void) -> u8;
    pub fn AddVectoredExceptionHandler(
        first: u32,
        handler: unsafe extern "system" fn(*mut ExceptionPointers) -> i32,
    ) -> *mut c_void;
    pub fn K32GetProcessMemoryInfo(
        process: *mut c_void,
        counters: *mut ProcessMemoryCountersEx,
        cb: u32,
    ) -> i32;
}

pub fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

pub fn private_bytes() -> usize {
    let mut c = ProcessMemoryCountersEx {
        cb: std::mem::size_of::<ProcessMemoryCountersEx>() as u32,
        ..Default::default()
    };
    unsafe {
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) == 0 {
            return 0;
        }
    }
    c.private_usage
}

pub fn query(addr: usize) -> Option<MemoryBasicInformation> {
    let mut mbi = MemoryBasicInformation::default();
    let n = unsafe {
        VirtualQuery(
            addr as *const c_void,
            &mut mbi,
            std::mem::size_of::<MemoryBasicInformation>(),
        )
    };
    (n != 0).then_some(mbi)
}

// ---- 镜像映射用的接口，与 linux.rs 相同 ----

/// 一段镜像内存的访问权限。没有"可写又可执行"这一种。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Protect {
    Read,
    Write,
    Execute,
}

/// 申请一块清零、可读写的地址空间。失败时返回空指针。
pub fn map(size: usize) -> *mut u8 {
    unsafe {
        VirtualAlloc(
            std::ptr::null_mut(),
            size,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    }
    .cast()
}

/// # Safety
/// 整个区间必须属于同一次 [`map`]。
pub unsafe fn protect(p: *mut u8, len: usize, how: Protect) -> bool {
    let prot = match how {
        Protect::Read => PAGE_READONLY,
        Protect::Write => PAGE_READWRITE,
        Protect::Execute => PAGE_EXECUTE_READ,
    };
    let mut old = 0u32;
    VirtualProtect(p.cast(), len, prot, &mut old) != 0
}

/// 归还 [`map`] 得到的整块地址空间，返回系统是否确认。
///
/// # Safety
/// `p` 和 `size` 必须与 [`map`] 时相同，之后不能再访问这块内存。
pub unsafe fn unmap(p: *mut u8, _size: usize) -> bool {
    VirtualFree(p.cast(), 0, MEM_RELEASE) != 0
}

pub fn flush_code(p: *mut u8, size: usize) {
    unsafe { FlushInstructionCache(GetCurrentProcess(), p.cast(), size) };
}

/// 登记异常展开表，让系统能在线代码里正确回溯栈。
///
/// # Safety
/// 表必须在 [`remove_unwind`] 之前保持有效。
pub unsafe fn add_unwind(table: *mut c_void, count: u32, base: u64) -> bool {
    RtlAddFunctionTable(table, count, base) != 0
}

/// # Safety
/// `table` 必须是登记过的展开表。
pub unsafe fn remove_unwind(table: *mut c_void) {
    RtlDeleteFunctionTable(table);
}

/// 作业对象的限制。只用到 `flags`，其余按系统的布局留空。
#[repr(C)]
#[derive(Default)]
struct JobLimits {
    times: [i64; 2],
    flags: u32,
    sizes: [usize; 2],
    processes: u32,
    affinity: usize,
    classes: [u32; 2],
    io: [u64; 6],
    memory: [usize; 4],
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(security: *const c_void, name: *const u16) -> *mut c_void;
    fn SetInformationJobObject(job: *mut c_void, class: i32, info: *const c_void, n: u32) -> i32;
    fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    fn TerminateJobObject(job: *mut c_void, code: u32) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[link(name = "ntdll")]
extern "system" {
    fn NtResumeProcess(process: *mut c_void) -> i32;
}

/// 一个子进程和它启动的全部进程。放在一个作业里，宿主意外退出时也跟着结束。
pub struct Tree(*mut c_void);

#[derive(Debug)]
pub(crate) struct ResumeError(pub u32);

impl std::fmt::Display for ResumeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("it did not keep running after it started")
    }
}
impl std::error::Error for ResumeError {}

// SAFETY: 句柄可以在任何线程上使用。
unsafe impl Send for Tree {}

impl Tree {
    pub fn prepare(cmd: &mut std::process::Command) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // 放进作业以后才让它开始，它启动的程序就一个也跑不掉。
        const CREATE_SUSPENDED: u32 = 4;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    }
    pub fn adopt(child: &std::process::Child) -> std::io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        const EXTENDED_LIMITS: i32 = 9;
        const KILL_ON_JOB_CLOSE: u32 = 0x2000;
        let limits = JobLimits {
            flags: KILL_ON_JOB_CLOSE,
            ..Default::default()
        };
        // SAFETY: 句柄由本进程持有，limits 的布局和长度符合系统的要求。
        unsafe {
            let job = Self(CreateJobObjectW(std::ptr::null(), std::ptr::null()));
            if job.0.is_null()
                || SetInformationJobObject(
                    job.0,
                    EXTENDED_LIMITS,
                    (&raw const limits).cast(),
                    std::mem::size_of::<JobLimits>() as u32,
                ) == 0
                || AssignProcessToJobObject(job.0, child.as_raw_handle()) == 0
            {
                return Err(std::io::Error::last_os_error());
            }
            let status = NtResumeProcess(child.as_raw_handle());
            if status < 0 {
                return Err(std::io::Error::other(ResumeError(status as u32)));
            }
            Ok(job)
        }
    }
    pub fn kill(&self) {
        // SAFETY: 句柄在丢弃以前有效。
        unsafe { TerminateJobObject(self.0, 1) };
    }
    /// 子进程结束了没有。结束时把它留下的也结束。
    pub fn settle(
        &self,
        child: &mut std::process::Child,
    ) -> std::io::Result<Option<std::process::ExitStatus>> {
        let status = child.try_wait()?;
        if status.is_some() {
            self.kill();
        }
        Ok(status)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: 只关闭一次。
            unsafe { CloseHandle(self.0) };
        }
    }
}
