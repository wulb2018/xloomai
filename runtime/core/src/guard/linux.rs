//! Linux 的故障处理：拦 SIGSEGV、SIGBUS、SIGILL、SIGFPE。
//!
//! - **备用信号栈。** 栈溢出时原来的栈已经不能用，处理函数必须在另一块栈上运行。备用栈是
//!   每个线程各自的，所以第一次执行线代码之前由 [`prepare_thread`] 装好。std 也给线程装了一个，
//!   但在支持 AVX-512 的机器上只比内核的最低要求大一点，不够把故障再转交出去，因此换成自己的。
//! - **转交。** 不属于线的故障交给原来的处理函数（std 用它报告宿主自己的栈溢出），原来没有就
//!   恢复系统默认动作，让进程照常崩溃，不吞掉宿主的 bug。
//! - **恢复。** 处理函数只改返回后的指令地址，让线程落到 [`resume`]，由它从保存点恢复全部寄存器。
//! - 处理函数里不加锁，不分配内存；认领线的故障时也不调用系统。
//! - 主线程和 glibc 线程的保护页不会因为溢出而失效，不需要重建。

use super::*;
use std::cell::UnsafeCell;
use std::mem::MaybeUninit;

const SIGNALS: [i32; 4] = [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE];

/// 备用信号栈的大小，另加一页保护页。
const ALT_STACK: usize = 64 * 1024;
const PAGE: usize = 4096;
/// EFLAGS 的方向标志。两种调用约定都要求函数边界上它是 0。
const FLAG_DIRECTION: i64 = 0x400;

/// 装上我们的处理函数之前，每个信号原来的处理方式。只在 `install` 里写，之后只读。
struct Previous(UnsafeCell<[MaybeUninit<libc::sigaction>; SIGNALS.len()]>);
unsafe impl Sync for Previous {}
static PREVIOUS: Previous = Previous(UnsafeCell::new(
    [const { MaybeUninit::uninit() }; SIGNALS.len()],
));

/// 本线程的备用信号栈，线程结束时撤下并释放。
struct AltStack {
    base: *mut c_void,
    size: usize,
}

impl Drop for AltStack {
    fn drop(&mut self) {
        unsafe {
            let mut cur: libc::stack_t = std::mem::zeroed();
            libc::sigaltstack(std::ptr::null(), &mut cur);
            if cur.ss_sp as usize == self.base as usize + PAGE {
                cur.ss_flags = libc::SS_DISABLE;
                libc::sigaltstack(&cur, std::ptr::null_mut());
            }
            libc::munmap(self.base, self.size);
        }
    }
}

thread_local! {
    static ALT: Cell<Option<AltStack>> = const { Cell::new(None) };
    /// 本线程已经准备好（处理函数会读下面两个值，所以它们不带析构）。
    static READY: Cell<bool> = const { Cell::new(false) };
    static STACK_LOW: Cell<usize> = const { Cell::new(0) };
    static GUARD_SIZE: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn install() {
    unsafe {
        let mut act: libc::sigaction = std::mem::zeroed();
        act.sa_sigaction = handler as *const () as usize;
        act.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
        libc::sigemptyset(&mut act.sa_mask);
        for (i, sig) in SIGNALS.into_iter().enumerate() {
            // 先记下原来的处理方式再安装：装好的那一刻就可能有别的线程进到 handler 里。
            let slot = (*PREVIOUS.0.get())[i].as_mut_ptr();
            let ok = libc::sigaction(sig, std::ptr::null(), slot) == 0
                && libc::sigaction(sig, &act, std::ptr::null_mut()) == 0;
            assert!(ok, "cannot install the handler of signal {sig}");
        }
    }
}

/// 查出本线程的栈范围，装上备用信号栈。每个线程只做一次。
pub(super) fn prepare_thread() {
    if READY.with(|r| r.replace(true)) {
        return;
    }
    stack_low();
    unsafe {
        let size = PAGE + ALT_STACK;
        let base = libc::mmap(
            std::ptr::null_mut(),
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
            -1,
            0,
        );
        assert!(
            base != libc::MAP_FAILED,
            "cannot allocate the alternate signal stack"
        );
        let alt = AltStack { base, size };
        let new = libc::stack_t {
            ss_sp: base.cast::<u8>().add(PAGE).cast(),
            ss_flags: 0,
            ss_size: ALT_STACK,
        };
        let ok = libc::mprotect(base, PAGE, libc::PROT_NONE) == 0
            && libc::sigaltstack(&new, std::ptr::null_mut()) == 0;
        assert!(ok, "cannot install the alternate signal stack");
        // 线程正在退出、线程局部变量已析构时留不下它，宁可漏掉这一块，也不能释放正在用的栈。
        let mut alt = Some(alt);
        if ALT.try_with(|a| a.set(alt.take())).is_err() {
            std::mem::forget(alt);
        }
    }
}

/// 本线程栈能用到的最低地址。第一次查询后记住：主线程的查询要读 /proc/self/maps。
pub(super) fn stack_low() -> usize {
    let low = STACK_LOW.with(|c| c.get());
    if low != 0 {
        return low;
    }
    unsafe {
        let mut attr = MaybeUninit::<libc::pthread_attr_t>::uninit();
        if libc::pthread_getattr_np(libc::pthread_self(), attr.as_mut_ptr()) != 0 {
            // 查不到就当作没有剩余空间，宿主回调会拒绝执行，而不是冒险溢出。
            return usize::MAX;
        }
        let (mut low, mut size, mut guard) = (std::ptr::null_mut(), 0usize, 0usize);
        libc::pthread_attr_getstack(attr.as_ptr(), &mut low, &mut size);
        libc::pthread_attr_getguardsize(attr.as_ptr(), &mut guard);
        libc::pthread_attr_destroy(attr.as_mut_ptr());
        GUARD_SIZE.with(|c| c.set(guard.max(PAGE)));
        STACK_LOW.with(|c| c.set(low as usize));
        low as usize
    }
}

/// Linux 的保护页不会因为溢出而失效，没有要重建的东西，总是返回 false。
pub fn reset_stack_guard() -> bool {
    false
}

/// 本线程栈上的保护页是否就位（测试用）。Linux 上一直在。
pub fn stack_guard_present() -> bool {
    true
}

/// 从保存点恢复寄存器，让 `guard_enter` 返回 1。处理函数把线程的 rip 指到这里，rcx 是保存点。
/// 恢复 rsp 之前不碰栈：栈可能已经耗尽。
#[unsafe(naked)]
unsafe extern "win64" fn resume(_buf: *const JmpBuf) -> ! {
    core::arch::naked_asm!(
        "mov rbx, [rcx + 0x00]",
        "mov rbp, [rcx + 0x08]",
        "mov rdi, [rcx + 0x10]",
        "mov rsi, [rcx + 0x18]",
        "mov r12, [rcx + 0x20]",
        "mov r13, [rcx + 0x28]",
        "mov r14, [rcx + 0x30]",
        "mov r15, [rcx + 0x38]",
        "movdqu xmm6, xmmword ptr [rcx + 0x50]",
        "movdqu xmm7, xmmword ptr [rcx + 0x60]",
        "movdqu xmm8, xmmword ptr [rcx + 0x70]",
        "movdqu xmm9, xmmword ptr [rcx + 0x80]",
        "movdqu xmm10, xmmword ptr [rcx + 0x90]",
        "movdqu xmm11, xmmword ptr [rcx + 0xa0]",
        "movdqu xmm12, xmmword ptr [rcx + 0xb0]",
        "movdqu xmm13, xmmword ptr [rcx + 0xc0]",
        "movdqu xmm14, xmmword ptr [rcx + 0xd0]",
        "movdqu xmm15, xmmword ptr [rcx + 0xe0]",
        "mov rsp, [rcx + 0x40]",
        "mov eax, 1",
        "jmp qword ptr [rcx + 0x48]",
    )
}

/// 出错指令是不是只有内核能执行的（Windows 单独报告这一类，Linux 混在 SIGSEGV 里）。
unsafe fn privileged(rip: u64) -> bool {
    let Some((_, hi)) = image_of(rip as usize) else {
        return false;
    };
    let p = rip as *const u8;
    match p.read() {
        // hlt、cli、sti、in、out
        0xF4 | 0xFA | 0xFB | 0xE4..=0xE7 | 0xEC..=0xEF | 0x6C..=0x6F => true,
        // 控制寄存器、调试寄存器、MSR、描述符表
        0x0F if (rip as usize) + 1 < hi => matches!(
            p.add(1).read(),
            0x00 | 0x01 | 0x06 | 0x08 | 0x09 | 0x20..=0x23 | 0x30 | 0x32
        ),
        _ => false,
    }
}

/// 把信号翻译成与 Windows 相同的故障种类和地址。
unsafe fn classify(sig: i32, info: *const libc::siginfo_t, rip: u64, rsp: u64) -> (u32, u64) {
    match sig {
        libc::SIGILL => (EXC_ILLEGAL_INSTRUCTION, 0),
        // x86 的除零和"最小值除以 -1"是同一个硬件异常，Linux 不再区分。
        // X 编译器在除法之前自己检查，两种情况分别报告，走不到这里。
        libc::SIGFPE => (EXC_INT_DIVIDE_BY_ZERO, 0),
        // 一般保护错误：内核不给出地址。Windows 用全 1 表示。
        libc::SIGSEGV if (*info).si_code == libc::SI_KERNEL => {
            if privileged(rip) {
                (EXC_PRIV_INSTRUCTION, 0)
            } else {
                (EXC_ACCESS_VIOLATION, u64::MAX)
            }
        }
        _ => {
            let addr = (*info).si_addr() as usize;
            let low = STACK_LOW.try_with(|c| c.get()).unwrap_or(0);
            let guard = GUARD_SIZE.try_with(|c| c.get()).unwrap_or(0);
            // 有的 glibc 把保护页算在栈的范围内，有的算在外面，两边都认。
            let hit = low != 0 && (low.saturating_sub(guard)..low + guard).contains(&addr);
            // 线的栈帧可以很大，检查栈时不移动 rsp，所以线里只看地址；宿主代码里还要求 rsp
            // 也快到底了，否则是探针在读一个恰好指向保护页的坏指针。
            let near = (rsp as usize) < low.saturating_add(HOST_STACK_RESERVE);
            if hit && (near || image_of(rip as usize).is_some()) {
                (EXC_STACK_OVERFLOW, 0)
            } else {
                (EXC_ACCESS_VIOLATION, addr as u64)
            }
        }
    }
}

unsafe extern "C" fn handler(sig: i32, info: *mut libc::siginfo_t, ctx: *mut c_void) {
    let regs = &mut (*ctx.cast::<libc::ucontext_t>()).uc_mcontext.gregs;
    let reg = |r: i32| regs[r as usize] as u64;
    // si_code <= 0 是别的进程或线程用 kill 发来的，不是本线程出的错。
    if (*info).si_code > 0 {
        let (code, addr) = classify(sig, info, reg(libc::REG_RIP), reg(libc::REG_RSP));
        if let Some(j) = accept(&Trap {
            code,
            rip: reg(libc::REG_RIP),
            rsp: reg(libc::REG_RSP),
            rbp: reg(libc::REG_RBP),
            addr,
            rax: reg(libc::REG_RAX),
            rcx: reg(libc::REG_RCX),
            rdx: reg(libc::REG_RDX),
            r8: reg(libc::REG_R8),
            r9: reg(libc::REG_R9),
            r10: reg(libc::REG_R10),
        }) {
            regs[libc::REG_RIP as usize] = resume as *const () as i64;
            regs[libc::REG_RCX as usize] = j as i64;
            regs[libc::REG_EFL as usize] &= !FLAG_DIRECTION;
            return;
        }
    }
    forward(sig, info, ctx);
}

/// 不属于线的故障：交给原来的处理函数，没有就恢复系统默认动作。
unsafe fn forward(sig: i32, info: *mut libc::siginfo_t, ctx: *mut c_void) {
    let i = SIGNALS.iter().position(|s| *s == sig).unwrap();
    let old = (*PREVIOUS.0.get())[i].assume_init_ref();
    let sent = (*info).si_code <= 0;
    match old.sa_sigaction {
        libc::SIG_IGN if sent => {}
        libc::SIG_DFL | libc::SIG_IGN => {
            let mut dfl: libc::sigaction = std::mem::zeroed();
            dfl.sa_sigaction = libc::SIG_DFL;
            libc::sigaction(sig, &dfl, std::ptr::null_mut());
            // 本线程出的错：返回后重新执行那条指令，按默认动作结束进程。别人发来的要再发一次。
            if sent {
                libc::raise(sig);
            }
        }
        f if old.sa_flags & libc::SA_SIGINFO != 0 => {
            let f: extern "C" fn(i32, *mut libc::siginfo_t, *mut c_void) = std::mem::transmute(f);
            f(sig, info, ctx);
            resend_if_given_up(sig, sent);
        }
        f => {
            let f: extern "C" fn(i32) = std::mem::transmute(f);
            f(sig);
            resend_if_given_up(sig, sent);
        }
    }
}

/// 原来的处理函数（例如 std 的）认不出故障时，会恢复默认动作后返回，指望出错的指令再执行一次。
/// 别的进程发来的信号没有出错的指令，会就此丢失，而我们的处理函数也已被换掉，线的故障从此
/// 拦不住。所以这时补发一次，让进程按默认动作结束。
unsafe fn resend_if_given_up(sig: i32, sent: bool) {
    if sent {
        let mut now: libc::sigaction = std::mem::zeroed();
        libc::sigaction(sig, std::ptr::null(), &mut now);
        if now.sa_sigaction == libc::SIG_DFL {
            libc::raise(sig);
        }
    }
}
