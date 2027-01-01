//! 线运行时支撑（X strand support）。
//!
//! 线镜像不链接 C 运行库，也不链接 Rust std，所以编译器生成的代码偶尔需要的
//! 几个底层符号由这里提供。线只依赖本 crate，它重新导出了整份 ABI。
//! 将来由 X 编译器生成线时，这些东西由编译器直接内联或自带。

#![no_std]
#![cfg(not(test))]
#![allow(non_upper_case_globals)]

use core::ffi::c_void;

pub use x_abi::*;

/// 线内 panic：把位置和消息放进寄存器，再触发非法指令异常（约定见 [`x_abi::PANIC_MAGIC`]）。
/// 宿主的故障隔离会拦下它，把本线标记为 Failed，进程照常运行。
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let (file, line) = match info.location() {
        Some(l) => (l.file(), l.line() as usize),
        None => ("", 0),
    };
    let msg = info
        .message()
        .as_str()
        .unwrap_or("(the message has format arguments, which R1 does not expand)");
    unsafe {
        core::arch::asm!(
            "ud2",
            in("rax") x_abi::PANIC_MAGIC,
            in("rcx") file.as_ptr(),
            in("rdx") file.len(),
            in("r8") line,
            in("r9") msg.as_ptr(),
            in("r10") msg.len(),
            options(noreturn, nostack),
        )
    }
}

// 以下内存函数：编译器在复制结构体等场合会生成对它们的调用。
// LLVM 不会把名为 memcpy/memset 的函数里的循环再改写成对自身的调用；
// memmove/memcmp 用 volatile 读防止被改写。

/// # Safety
/// 源与目标必须分别可读、可写至少 n 字节，且不重叠。
#[no_mangle]
pub unsafe extern "C" fn memcpy(to: *mut c_void, from: *const c_void, n: usize) -> *mut c_void {
    let (dst, src) = (to.cast::<u8>(), from.cast::<u8>());
    let mut i = 0;
    while i < n {
        *dst.add(i) = *src.add(i);
        i += 1;
    }
    to
}

/// # Safety
/// 目标必须可写至少 n 字节。
#[no_mangle]
pub unsafe extern "C" fn memset(to: *mut c_void, c: i32, n: usize) -> *mut c_void {
    let dst = to.cast::<u8>();
    let mut i = 0;
    while i < n {
        *dst.add(i) = c as u8;
        i += 1;
    }
    to
}

/// # Safety
/// 源与目标必须分别可读、可写至少 n 字节，可以重叠。
#[no_mangle]
pub unsafe extern "C" fn memmove(to: *mut c_void, from: *const c_void, n: usize) -> *mut c_void {
    let (dst, src) = (to.cast::<u8>(), from.cast::<u8>());
    if (dst as usize) <= (src as usize) {
        let mut i = 0;
        while i < n {
            *dst.add(i) = core::ptr::read_volatile(src.add(i));
            i += 1;
        }
    } else {
        let mut i = n;
        while i > 0 {
            i -= 1;
            *dst.add(i) = core::ptr::read_volatile(src.add(i));
        }
    }
    to
}

/// # Safety
/// 两段内存都必须可读至少 n 字节。
#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    let (a, b) = (a.cast::<u8>(), b.cast::<u8>());
    let mut i = 0;
    while i < n {
        let (x, y) = (
            core::ptr::read_volatile(a.add(i)),
            core::ptr::read_volatile(b.add(i)),
        );
        if x != y {
            return x as i32 - y as i32;
        }
        i += 1;
    }
    0
}

/// 预编译的 core 带着 MSVC 的异常处理例程引用。线里 panic 直接中止，不会展开，
/// 所以这里只回答"本帧不处理"（ExceptionContinueSearch = 1），让异常继续向外找处理者。
#[no_mangle]
pub extern "C" fn __CxxFrameHandler3(
    _record: *mut c_void,
    _frame: *mut c_void,
    _context: *mut c_void,
    _dispatcher: *mut c_void,
) -> i32 {
    1
}

/// MSVC 工具链在用到浮点数时要求存在这个符号。
#[no_mangle]
pub static _fltused: i32 = 0;
