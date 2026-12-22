//! 故障隔离：线代码里的 panic 或硬件异常（访问违例、非法指令、整数除零……）不再让进程崩溃。
//!
//! 原理：
//! 1. 每次从宿主调用线代码都经过 [`call`]。它用一小段汇编（`guard_enter`）保存
//!    宿主的非易失寄存器和返回点，然后才调用线函数；
//! 2. 进程里装一个向量化异常处理器。异常发生时，如果当前线程处在受保护调用中、
//!    且出错指令位于某个已登记的线镜像里，就把 CPU 上下文改回保存的状态，
//!    让 `guard_enter` 像正常返回一样返回 1；
//! 3. 被跳过的只有线自己的栈帧。线不持有需要析构的东西（内存都在内存区里，
//!    由宿主整块回收），所以直接丢弃这些栈帧是安全的——这是 X 内存模型带来的便利。
//!
//! 栈溢出：线里无限递归之类的栈溢出也在这里拦下。异常处理器运行在几乎耗尽的栈上
//! （只剩系统按"栈保证"预留的几页），所以它只做恢复上下文这一件事；回到正常栈之后，
//! [`call`] 再像 MSVC 的 `_resetstkoflw` 那样重建本线程的保护页——否则同一线程第二次
//! 溢出时就没有保护页了，会直接撞进未提交的内存。
//!
//! 宿主代码：线能让宿主代码出错的途径只有宿主回调（`HostApi` 与 `wake`），所以那里加固：
//! - 线交来的指针一律经 [`probe`] 读写：它和 [`call`] 一样保存返回点，但拦截闭包里**任何地址**的
//!   访问违例（闭包只做拷贝，不持锁、不分配）；
//! - 回调入口先检查剩余栈（[`enter_host`]），不够就拒绝，所以回调体内不会栈溢出；
//!   溢出若发生在"进入回调的那一刻"（回调序言，尚未持有任何状态），按线故障处理。
//!
//! 其余宿主代码里的异常仍是宿主自己的 bug，不拦截。

use crate::win;
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Once;

const TEXT: usize = 192;

const EXC_ACCESS_VIOLATION: u32 = 0xC000_0005;
const EXC_ILLEGAL_INSTRUCTION: u32 = 0xC000_001D;
const EXC_INT_DIVIDE_BY_ZERO: u32 = 0xC000_0094;
const EXC_INT_OVERFLOW: u32 = 0xC000_0095;
const EXC_PRIV_INSTRUCTION: u32 = 0xC000_0096;
pub const EXC_STACK_OVERFLOW: u32 = 0xC000_00FD;

/// 每根线程至少保证这么多栈留给异常处理（`SetThreadStackGuarantee`）。
const STACK_GUARANTEE: u32 = 64 * 1024;

const CONTINUE_EXECUTION: i32 = -1;
const CONTINUE_SEARCH: i32 = 0;

// x64 CONTEXT 结构里各寄存器的偏移。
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

/// 线 panic 的位置与消息。
#[derive(Debug, Clone)]
pub struct PanicSite {
    pub message: String,
    pub file: String,
    pub line: u32,
}

/// 一次被拦下的故障。
#[derive(Debug, Clone)]
pub struct Fault {
    pub code: u32,
    /// 出错指令的地址。
    pub rip: usize,
    /// 访问违例时被访问的地址。
    pub addr: usize,
    pub panic: Option<PanicSite>,
}

impl Fault {
    pub fn describe(&self) -> String {
        if let Some(p) = &self.panic {
            return format!("panic：{}（{}:{}）", p.message, p.file, p.line);
        }
        match self.code {
            EXC_ACCESS_VIOLATION => format!("访问违例：读写地址 {:#x}", self.addr),
            EXC_ILLEGAL_INSTRUCTION => "非法指令".into(),
            EXC_INT_DIVIDE_BY_ZERO => "整数除零".into(),
            EXC_INT_OVERFLOW => "整数溢出".into(),
            EXC_PRIV_INSTRUCTION => "特权指令".into(),
            EXC_STACK_OVERFLOW => "栈溢出".into(),
            c => format!("异常 {c:#x}"),
        }
    }
}

/// 保存点：rbx rbp rdi rsi r12 r13 r14 r15、返回后的 rsp、返回地址，以及 xmm6–xmm15。
#[repr(C)]
struct JmpBuf {
    gpr: [u64; 10],
    xmm: [[u8; 16]; 10],
}

/// 异常处理器写入的原始记录（处理器里不能分配内存，所以用定长缓冲）。
#[repr(C)]
struct Raw {
    code: u32,
    rip: u64,
    addr: u64,
    panic: bool,
    line: u32,
    file: [u8; TEXT],
    file_len: usize,
    msg: [u8; TEXT],
    msg_len: usize,
}

#[repr(C)]
struct Guard {
    jmp: JmpBuf,
    /// 探针模式：拦截任何地址上的访问违例（宿主读写线交来的指针时用）。
    any: bool,
    prev: *mut Guard,
    raw: Raw,
}

thread_local! {
    static CURRENT: Cell<*mut Guard> = const { Cell::new(std::ptr::null_mut()) };
    static GUARANTEED: Cell<bool> = const { Cell::new(false) };
    /// 正在执行宿主回调的函数体（已过入口检查）。
    static IN_HOST: Cell<bool> = const { Cell::new(false) };
}

/// 宿主回调入口至少要剩这么多栈。
const HOST_STACK_RESERVE: usize = 128 * 1024;

/// 宿主回调的作用域：存在期间标记"在宿主代码体内"。
pub struct HostScope {
    prev: bool,
}

impl Drop for HostScope {
    fn drop(&mut self) {
        IN_HOST.with(|h| h.set(self.prev));
    }
}

/// 宿主回调入口：剩余栈不足时返回 None（调用方应拒绝这次回调）。
pub fn enter_host() -> Option<HostScope> {
    if stack_left() < HOST_STACK_RESERVE {
        return None;
    }
    Some(HostScope {
        prev: IN_HOST.with(|h| h.replace(true)),
    })
}

/// 本线程剩余的栈空间（到栈预留区底部）。
pub fn stack_left() -> usize {
    let (mut low, mut high) = (0usize, 0usize);
    unsafe { win::GetCurrentThreadStackLimits(&mut low, &mut high) };
    let sp = &low as *const usize as usize;
    sp.saturating_sub(low)
}

/// 在探针模式下执行 `f`：其中任何地址上的访问违例都被拦下，返回 Err。
/// `f` 只应做内存拷贝，不持锁、不分配、不持有需要析构的值。
pub fn probe<F: FnOnce() -> R, R>(f: F) -> Result<R, Fault> {
    guarded(f, true)
}

/// 把线交来的一段内存拷出来；指针无效时返回 None。
pub fn copy_in(ptr: usize, len: usize) -> Option<Vec<u8>> {
    if len == 0 {
        return Some(Vec::new());
    }
    ptr.checked_add(len)?;
    let mut buf = vec![0u8; len];
    let dst = buf.as_mut_ptr() as usize;
    probe(|| unsafe {
        for i in 0..len {
            let b = std::ptr::read_volatile((ptr + i) as *const u8);
            std::ptr::write((dst + i) as *mut u8, b);
        }
    })
    .ok()?;
    Some(buf)
}

/// 往线交来的地址写一个值；地址无效时返回 false。
/// # Safety
/// 若地址可写，调用者须确保目标属于当前调用且可独占写入 T。
pub(crate) unsafe fn write_out<T: Copy>(ptr: *mut T, v: T) -> bool {
    if ptr.is_null() || !ptr.is_aligned() {
        return false;
    }
    probe(|| unsafe { std::ptr::write_volatile(ptr, v) }).is_ok()
}

/// 已登记的线镜像区间。异常处理器里不能拿锁（拿不到就会把线故障误判成宿主故障、
/// 拿阻塞锁又可能死锁），所以用固定大小的无锁槽位：`lo == 0` 表示空槽。
/// 登记时先占槽、再写 `hi`、最后以 Release 发布 `lo`；查找时以 Acquire 读 `lo` 再读 `hi`。
const SLOTS: usize = 4096;
static IMAGES: [(AtomicUsize, AtomicUsize); SLOTS] =
    [const { (AtomicUsize::new(0), AtomicUsize::new(0)) }; SLOTS];
static INSTALL: Once = Once::new();

/// 登记一段线代码所在的地址区间；只有这些区间里的故障会被拦截。
pub(crate) fn register_image(lo: usize, hi: usize) -> Result<(), String> {
    assert!(lo != 0);
    for (l, h) in IMAGES.iter() {
        // 先用 usize::MAX 占住空槽（查找时 lo = MAX 不会命中任何地址），再填 hi，最后发布 lo。
        if l.compare_exchange(0, usize::MAX, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            h.store(hi, Ordering::Relaxed);
            l.store(lo, Ordering::Release);
            return Ok(());
        }
    }
    Err(format!("同时映射的线镜像超过 {SLOTS} 个"))
}

pub fn unregister_image(lo: usize) {
    for (l, _) in IMAGES.iter() {
        if l.compare_exchange(lo, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            return;
        }
    }
}

fn image_of(addr: usize) -> Option<(usize, usize)> {
    IMAGES.iter().find_map(|(l, h)| {
        let lo = l.load(Ordering::Acquire);
        let hi = h.load(Ordering::Relaxed);
        (lo != 0 && addr >= lo && addr < hi).then_some((lo, hi))
    })
}

/// 保存寄存器后调用 `f(data)`；正常返回 0，被异常处理器拉回时返回 1。
#[unsafe(naked)]
unsafe extern "win64" fn guard_enter(
    buf: *mut JmpBuf,
    f: unsafe extern "win64" fn(*mut c_void),
    data: *mut c_void,
) -> u64 {
    core::arch::naked_asm!(
        "mov [rcx + 0x00], rbx",
        "mov [rcx + 0x08], rbp",
        "mov [rcx + 0x10], rdi",
        "mov [rcx + 0x18], rsi",
        "mov [rcx + 0x20], r12",
        "mov [rcx + 0x28], r13",
        "mov [rcx + 0x30], r14",
        "mov [rcx + 0x38], r15",
        "lea rax, [rsp + 8]",
        "mov [rcx + 0x40], rax",
        "mov rax, [rsp]",
        "mov [rcx + 0x48], rax",
        "movdqu xmmword ptr [rcx + 0x50], xmm6",
        "movdqu xmmword ptr [rcx + 0x60], xmm7",
        "movdqu xmmword ptr [rcx + 0x70], xmm8",
        "movdqu xmmword ptr [rcx + 0x80], xmm9",
        "movdqu xmmword ptr [rcx + 0x90], xmm10",
        "movdqu xmmword ptr [rcx + 0xa0], xmm11",
        "movdqu xmmword ptr [rcx + 0xb0], xmm12",
        "movdqu xmmword ptr [rcx + 0xc0], xmm13",
        "movdqu xmmword ptr [rcx + 0xd0], xmm14",
        "movdqu xmmword ptr [rcx + 0xe0], xmm15",
        // 32 字节影子空间 + 8 字节对齐，然后调用 f(data)
        "sub rsp, 40",
        "mov rax, rdx",
        "mov rcx, r8",
        "call rax",
        "add rsp, 40",
        "xor eax, eax",
        "ret",
    )
}

unsafe extern "win64" fn trampoline<F: FnOnce() -> R, R>(p: *mut c_void) {
    let p = &mut *(p as *mut (Option<F>, Option<R>));
    if let Some(f) = p.0.take() {
        p.1 = Some(f());
    }
}

/// 在保护下执行一段会进入线代码的闭包。
///
/// 约定：闭包里只做"调用线函数"这一件事，不持有锁、RefCell 借用或带析构的值——
/// 发生故障时闭包自身的栈帧也会被丢弃。
pub fn call<F: FnOnce() -> R, R>(f: F) -> Result<R, Fault> {
    guarded(f, false)
}

fn guarded<F: FnOnce() -> R, R>(f: F, any: bool) -> Result<R, Fault> {
    INSTALL.call_once(|| unsafe {
        win::AddVectoredExceptionHandler(1, handler);
    });
    GUARANTEED.with(|done| {
        if !done.get() {
            ensure_stack_guarantee();
            done.set(true);
        }
    });
    let mut g: Guard = unsafe { std::mem::zeroed() };
    g.any = any;
    g.prev = CURRENT.with(|c| c.get());
    let gp = &mut g as *mut Guard;
    CURRENT.with(|c| c.set(gp));
    let mut payload: (Option<F>, Option<R>) = (Some(f), None);
    let rc = unsafe {
        guard_enter(
            &mut (*gp).jmp,
            trampoline::<F, R>,
            &mut payload as *mut _ as *mut c_void,
        )
    };
    CURRENT.with(|c| c.set(g.prev));
    if rc == 0 {
        return Ok(payload.1.take().expect("受保护调用没有产出结果"));
    }
    let raw = &g.raw;
    if raw.code == EXC_STACK_OVERFLOW {
        // 现在已回到 guard_enter 的栈帧，栈很充裕，可以重建保护页了。
        reset_stack_guard();
    }
    let text = |buf: &[u8], len: usize| String::from_utf8_lossy(&buf[..len.min(TEXT)]).into_owned();
    Err(Fault {
        code: raw.code,
        rip: raw.rip as usize,
        addr: raw.addr as usize,
        panic: raw.panic.then(|| PanicSite {
            message: text(&raw.msg, raw.msg_len),
            file: text(&raw.file, raw.file_len),
            line: raw.line,
        }),
    })
}

/// 确保本线程为异常处理预留了足够的栈（std 创建的线程默认是 20 KiB）。
fn ensure_stack_guarantee() {
    let mut cur = 0u32;
    unsafe {
        win::SetThreadStackGuarantee(&mut cur); // 传 0：只查询
        if cur < STACK_GUARANTEE {
            let mut want = STACK_GUARANTEE;
            win::SetThreadStackGuarantee(&mut want);
        }
    }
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

/// 把线镜像里的一段字符串拷进定长缓冲；指针不在该镜像内就不读。
unsafe fn copy_str(dst: &mut [u8; TEXT], ptr: u64, len: u64, image: (usize, usize)) -> usize {
    let (p, n) = (ptr as usize, (len as usize).min(TEXT));
    if p < image.0 || p.saturating_add(n) > image.1 {
        return 0;
    }
    std::ptr::copy_nonoverlapping(p as *const u8, dst.as_mut_ptr(), n);
    n
}

#[repr(C)]
pub struct ExceptionPointers {
    record: *mut u8,
    context: *mut u8,
}

unsafe extern "system" fn handler(info: *mut ExceptionPointers) -> i32 {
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
    let g = CURRENT
        .try_with(|c| c.get())
        .unwrap_or(std::ptr::null_mut());
    if g.is_null() {
        return CONTINUE_SEARCH;
    }
    if (*g).jmp.gpr[9] == 0 {
        return CONTINUE_SEARCH; // 返回点还没保存好
    }
    let rip = rd(ctx, CTX_RIP);
    let image = match image_of(rip as usize) {
        Some(image) => image,
        // 探针：宿主在读写线交来的指针，指针是坏的。
        None if (*g).any && code == EXC_ACCESS_VIOLATION => (0, 0),
        // 栈溢出发生在进入宿主回调的那一刻（回调序言，尚未持有任何状态）：栈是线耗尽的。
        None if code == EXC_STACK_OVERFLOW && !IN_HOST.try_with(|h| h.get()).unwrap_or(true) => {
            (0, 0)
        }
        None => return CONTINUE_SEARCH, // 宿主代码里的异常，不归这里管
    };

    let raw = &mut (*g).raw;
    raw.code = code;
    raw.rip = rip;
    if code == EXC_ACCESS_VIOLATION {
        raw.addr = (rec.add(0x28) as *const u64).read_unaligned(); // ExceptionInformation[1]
    }
    if code == EXC_ILLEGAL_INSTRUCTION && rd(ctx, CTX_RAX) == x_abi::PANIC_MAGIC {
        raw.panic = true;
        raw.file_len = copy_str(&mut raw.file, rd(ctx, CTX_RCX), rd(ctx, CTX_RDX), image);
        raw.line = rd(ctx, CTX_R8) as u32;
        raw.msg_len = copy_str(&mut raw.msg, rd(ctx, CTX_R9), rd(ctx, CTX_R10), image);
    }

    // 恢复到 guard_enter 返回点，返回值 1。
    let j = &(*g).jmp;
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
    CONTINUE_EXECUTION
}
