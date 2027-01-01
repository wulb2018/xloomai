//! 故障隔离：线代码里的 panic 或硬件异常（访问违例、非法指令、整数除零……）不再让进程崩溃。
//!
//! 原理：
//! 1. 每次从宿主调用线代码都经过 [`call`]。它用一小段汇编（`guard_enter`）保存
//!    宿主的非易失寄存器和返回点，然后才调用线函数；
//! 2. 进程里装一个故障处理器（Windows 是向量化异常处理器，Linux 是信号处理函数）。
//!    故障发生时，如果当前线程处在受保护调用中、且出错指令位于某个已登记的线镜像里，
//!    就把 CPU 上下文改回保存的状态，让 `guard_enter` 像正常返回一样返回 1；
//! 3. 被跳过的只有线自己的栈帧。线不持有需要析构的东西（内存都在内存区里，
//!    由宿主整块回收），所以直接丢弃这些栈帧是安全的——这是 X 内存模型带来的便利。
//!
//! 栈溢出：线里无限递归之类的栈溢出也在这里拦下，同一线程可以反复溢出。处理器在 Windows 上
//! 用系统预留的几页栈，在 Linux 上用单独的备用栈，两边都只做恢复上下文这一件事。
//! 细节见 `guard/windows.rs` 和 `guard/linux.rs`。
//!
//! 宿主代码：线能让宿主代码出错的途径只有宿主回调（`HostApi` 与 `wake`），所以那里加固：
//! - 线交来的指针一律经 [`probe`] 读写：它和 [`call`] 一样保存返回点，但拦截闭包里**任何地址**的
//!   访问违例（闭包只做拷贝，不持锁、不分配）；
//! - 回调入口先检查剩余栈（[`enter_host`]），不够就拒绝，所以回调体内不会栈溢出；
//!   溢出若发生在"进入回调的那一刻"（回调序言，尚未持有任何状态），按线故障处理。
//!
//! 其余宿主代码里的异常仍是宿主自己的 bug，不拦截。

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Once;

#[cfg(windows)]
#[path = "guard/windows.rs"]
mod trap;
#[cfg(target_os = "linux")]
#[path = "guard/linux.rs"]
mod trap;

pub use trap::{reset_stack_guard, stack_guard_present};

const TEXT: usize = 192;

// 故障种类沿用 Windows 的异常码。Linux 的信号在 guard/linux.rs 里翻译成同一套，
// 所以两个系统上事件里的文字相同。

const EXC_ACCESS_VIOLATION: u32 = 0xC000_0005;
const EXC_ILLEGAL_INSTRUCTION: u32 = 0xC000_001D;
const EXC_INT_DIVIDE_BY_ZERO: u32 = 0xC000_0094;
const EXC_INT_OVERFLOW: u32 = 0xC000_0095;
const EXC_PRIV_INSTRUCTION: u32 = 0xC000_0096;
pub const EXC_STACK_OVERFLOW: u32 = 0xC000_00FD;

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
    /// 线自己的代码出错时，出错的指令和一层层调用者的地址，从里到外。
    /// 调用者的地址落在那条调用指令里。只记最里面的 [`TRACE`] 层。
    pub trace: Vec<usize>,
}

/// 往调用者最多记多少层。
const TRACE: usize = 256;

impl Fault {
    pub fn describe(&self) -> String {
        if let Some(p) = &self.panic {
            return format!("panic: {} ({}:{})", p.message, p.file, p.line);
        }
        match self.code {
            EXC_ACCESS_VIOLATION => format!("access violation at address {:#x}", self.addr),
            EXC_ILLEGAL_INSTRUCTION => "illegal instruction".into(),
            EXC_INT_DIVIDE_BY_ZERO => "integer divided by zero".into(),
            EXC_INT_OVERFLOW => "integer overflow".into(),
            EXC_PRIV_INSTRUCTION => "privileged instruction".into(),
            EXC_STACK_OVERFLOW => "stack overflow".into(),
            c => format!("exception {c:#x}"),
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
    /// 正在执行宿主回调的函数体（已过入口检查）。
    static IN_HOST: Cell<bool> = const { Cell::new(false) };
    /// 最近一次故障的 [`Fault::trace`]。处理器里不能分配内存，写在这里。
    static STEPS: [Cell<usize>; TRACE] = const { [const { Cell::new(0) }; TRACE] };
    static DEPTH: Cell<usize> = const { Cell::new(0) };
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
    let here = 0u8;
    (&here as *const u8 as usize).saturating_sub(trap::stack_low())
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
    Err(format!(
        "more than {SLOTS} strand images are mapped at the same time"
    ))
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
    INSTALL.call_once(trap::install);
    trap::prepare_thread();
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
        return Ok(payload
            .1
            .take()
            .expect("the protected call produced no result"));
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
        trace: STEPS.with(|steps| {
            let depth = DEPTH.with(|d| d.replace(0));
            steps[..depth].iter().map(Cell::get).collect()
        }),
    })
}

/// 顺着栈帧往调用者走，记下每一层。只走线的代码，到宿主就停。
///
/// 在异常处理器里调用。只读 `rsp` 和 `end`（保护它的宿主栈帧）之间，这一段都已经用过。
unsafe fn trace(rip: usize, rsp: usize, rbp: usize, end: usize) {
    let _ = STEPS.try_with(|steps| {
        let (mut depth, mut pc, mut low, mut frame) = (0, rip, rsp, rbp);
        // 出错的指令不在线的代码里时（刚进宿主就用完了栈），从调用者开始。
        while depth == 0 || image_of(pc).is_some() {
            if image_of(pc).is_some() {
                steps[depth].set(pc);
                depth += 1;
            }
            if depth == TRACE || frame < low || frame % 8 != 0 || frame.saturating_add(16) > end {
                break;
            }
            low = frame + 16;
            // 返回地址在调用指令后面，减一才落在那条指令里。
            pc = ((frame + 8) as *const usize).read().wrapping_sub(1);
            frame = (frame as *const usize).read();
        }
        let _ = DEPTH.try_with(|d| d.set(depth));
    });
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

/// 出错那一刻的现场：故障种类、指令地址、被访问的地址，以及 panic 约定用到的寄存器。
struct Trap {
    code: u32,
    rip: u64,
    rsp: u64,
    rbp: u64,
    addr: u64,
    rax: u64,
    rcx: u64,
    rdx: u64,
    r8: u64,
    r9: u64,
    r10: u64,
}

/// 判断故障是否由线引起。是就记下原因，返回要恢复到的保存点；不是则返回 None，交还系统处理。
///
/// 在异常处理器或信号处理函数里调用：不加锁，不分配内存，不调用系统。
unsafe fn accept(t: &Trap) -> Option<*const JmpBuf> {
    let g = CURRENT
        .try_with(|c| c.get())
        .unwrap_or(std::ptr::null_mut());
    if g.is_null() || (*g).jmp.gpr[9] == 0 {
        return None; // 不在受保护调用里，或者返回点还没保存好
    }
    let image = match image_of(t.rip as usize) {
        Some(image) => image,
        // 探针：宿主在读写线交来的指针，指针是坏的。
        None if (*g).any && t.code == EXC_ACCESS_VIOLATION => (0, 0),
        // 栈溢出发生在进入宿主回调的那一刻（回调序言，尚未持有任何状态）：栈是线耗尽的。
        None if t.code == EXC_STACK_OVERFLOW && !IN_HOST.try_with(|h| h.get()).unwrap_or(true) => {
            (0, 0)
        }
        None => return None, // 宿主代码里的异常，不归这里管
    };

    if !(*g).any {
        trace(t.rip as usize, t.rsp as usize, t.rbp as usize, g as usize);
    }
    let raw = &mut (*g).raw;
    raw.code = t.code;
    raw.rip = t.rip;
    if t.code == EXC_ACCESS_VIOLATION {
        raw.addr = t.addr;
    }
    if t.code == EXC_ILLEGAL_INSTRUCTION && t.rax == x_abi::PANIC_MAGIC {
        raw.panic = true;
        raw.file_len = copy_str(&mut raw.file, t.rcx, t.rdx, image);
        raw.line = t.r8 as u32;
        raw.msg_len = copy_str(&mut raw.msg, t.r9, t.r10, image);
    }
    Some(&(*g).jmp)
}
