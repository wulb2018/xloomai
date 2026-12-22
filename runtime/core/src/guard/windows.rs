//! Windows 的故障处理：向量化异常处理器。
//!
//! 栈溢出：异常处理器运行在几乎耗尽的栈上（只剩系统按"栈保证"预留的几页），所以它只做
//! 恢复上下文这一件事；回到正常栈之后，再像 MSVC 的 `_resetstkoflw` 那样重建本线程的
//! 保护页——否则同一线程第二次溢出时就没有保护页了，会直接撞进未提交的内存。

use super::*;
use crate::win;

/// 每根线程至少保证这么多栈留给异常处理（`SetThreadStackGuarantee`）。
const STACK_GUARANTEE: u32 = 64 * 1024;

const CONTINUE_EXECUTION: i32 = -1;
const CONTINUE_SEARCH: i32 = 0;

// x64 CONTEXT 结构里各寄存器的偏移。
const CTX_EFLAGS: usize = 0x44;
const CTX_RAX: usize = 0x78;
const CTX_RCX: usize = 0x80;
const CTX_RDX: usize = 0x88;
const CTX_RBX: usize = 0x90;
const CTX_RSP: usize = 0x98;
const CTX_RBP: usize = 0xA0;
const CTX_RSI: usize = 0xA8;
const CTX_RDI: usize = 0xB0;
const CTX_R8: usize = 0xB8;
const CTX_R9: usize = 0xC0;
const CTX_R10: usize = 0xC8;
const CTX_R12: usize = 0xD8;
const CTX_R13: usize = 0xE0;
const CTX_R14: usize = 0xE8;
const CTX_R15: usize = 0xF0;
const CTX_RIP: usize = 0xF8;
const CTX_XMM6: usize = 0x200;
/// EFLAGS 的方向标志。调用约定要求函数边界上它是 0，线出错时可能正好置着。
const FLAG_DIRECTION: u32 = 0x400;

thread_local! {
    static GUARANTEED: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn install() {
    unsafe { win::AddVectoredExceptionHandler(1, handler) };
}

/// 确保本线程为异常处理预留了足够的栈（std 创建的线程默认是 20 KiB）。
pub(super) fn prepare_thread() {
    GUARANTEED.with(|done| {
        if done.replace(true) {
            return;
        }
        let mut cur = 0u32;
        unsafe {
            win::SetThreadStackGuarantee(&mut cur); // 传 0：只查询
            if cur < STACK_GUARANTEE {
                let mut want = STACK_GUARANTEE;
                win::SetThreadStackGuarantee(&mut want);
            }
        }
    });
}

/// 本线程栈预留区的最低地址。
pub(super) fn stack_low() -> usize {
    let (mut low, mut high) = (0usize, 0usize);
    unsafe { win::GetCurrentThreadStackLimits(&mut low, &mut high) };
    low
}

/// 栈溢出后重建本线程的保护页（相当于 MSVC 的 `_resetstkoflw`）。
///
/// 溢出时系统已把保护页连同栈保证区一起提交成普通页，保护页没了。这里找到栈上最低的
/// 已提交页，在那里重新放上"保护页 + 栈保证"大小的 PAGE_GUARD 区。之前消耗掉的栈页
/// 保持提交（每根线程最多一次性占满自己的栈预留，不随溢出次数增长）。
/// 返回是否成功；不成功说明保护页本来就在，或者栈剩余空间太小。
pub fn reset_stack_guard() -> bool {
    let (mut low, mut high) = (0usize, 0usize);
    unsafe { win::GetCurrentThreadStackLimits(&mut low, &mut high) };
    let sp = &low as *const usize as usize;
    let Some(bottom) = win::query(low) else {
        return false;
    };
    let committed = if bottom.state == win::MEM_RESERVE {
        low + bottom.region_size
    } else {
        low
    };
    let Some(region) = win::query(committed) else {
        return false;
    };
    if region.state != win::MEM_COMMIT || region.protect & win::PAGE_GUARD != 0 {
        return false;
    }
    let mut guarantee = 0u32;
    unsafe { win::SetThreadStackGuarantee(&mut guarantee) };
    let size = win::PAGE_SIZE + (guarantee as usize).div_ceil(win::PAGE_SIZE) * win::PAGE_SIZE;
    if committed + size + 4 * win::PAGE_SIZE > sp {
        return false;
    }
    let mut old = 0u32;
    unsafe {
        win::VirtualProtect(
            committed as *mut c_void,
            size,
            win::PAGE_READWRITE | win::PAGE_GUARD,
            &mut old,
        ) != 0
    }
}

/// 本线程栈上的保护页是否就位（测试用）。
pub fn stack_guard_present() -> bool {
    let (mut low, mut high) = (0usize, 0usize);
    unsafe { win::GetCurrentThreadStackLimits(&mut low, &mut high) };
    let mut addr = low;
    while addr < high {
        let Some(r) = win::query(addr) else {
            return false;
        };
        if r.state == win::MEM_COMMIT {
            return r.protect & win::PAGE_GUARD != 0;
        }
        addr = r.base_address + r.region_size;
    }
    false
}

unsafe fn rd(ctx: *mut u8, off: usize) -> u64 {
    (ctx.add(off) as *const u64).read_unaligned()
}

unsafe fn wr(ctx: *mut u8, off: usize, v: u64) {
    (ctx.add(off) as *mut u64).write_unaligned(v)
}

unsafe extern "system" fn handler(info: *mut win::ExceptionPointers) -> i32 {
    let (rec, ctx) = ((*info).record, (*info).context);
    let code = (rec as *const u32).read();
    if !matches!(
        code,
        EXC_ACCESS_VIOLATION
            | EXC_ILLEGAL_INSTRUCTION
            | EXC_INT_DIVIDE_BY_ZERO
            | EXC_INT_OVERFLOW
            | EXC_PRIV_INSTRUCTION
            | EXC_STACK_OVERFLOW
    ) {
        return CONTINUE_SEARCH;
    }
    let addr = if code == EXC_ACCESS_VIOLATION {
        (rec.add(0x28) as *const u64).read_unaligned() // ExceptionInformation[1]
    } else {
        0
    };
    let Some(j) = accept(&Trap {
        code,
        rip: rd(ctx, CTX_RIP),
        rsp: rd(ctx, CTX_RSP),
        rbp: rd(ctx, CTX_RBP),
        addr,
        rax: rd(ctx, CTX_RAX),
        rcx: rd(ctx, CTX_RCX),
        rdx: rd(ctx, CTX_RDX),
        r8: rd(ctx, CTX_R8),
        r9: rd(ctx, CTX_R9),
        r10: rd(ctx, CTX_R10),
    }) else {
        return CONTINUE_SEARCH;
    };

    // 恢复到 guard_enter 返回点，返回值 1。
    let j = &*j;
    for (off, v) in [
        (CTX_RBX, j.gpr[0]),
        (CTX_RBP, j.gpr[1]),
        (CTX_RDI, j.gpr[2]),
        (CTX_RSI, j.gpr[3]),
        (CTX_R12, j.gpr[4]),
        (CTX_R13, j.gpr[5]),
        (CTX_R14, j.gpr[6]),
        (CTX_R15, j.gpr[7]),
        (CTX_RSP, j.gpr[8]),
        (CTX_RIP, j.gpr[9]),
        (CTX_RAX, 1),
    ] {
        wr(ctx, off, v);
    }
    for (i, x) in j.xmm.iter().enumerate() {
        std::ptr::copy_nonoverlapping(x.as_ptr(), ctx.add(CTX_XMM6 + 16 * i), 16);
    }
    *ctx.add(CTX_EFLAGS).cast::<u32>() &= !FLAG_DIRECTION;
    CONTINUE_EXECUTION
}
