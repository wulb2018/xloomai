//! X 线 ABI v4 和 v5
//!
//! 运行时（x_runtime）与原生线之间唯一的接口。X 编译器生成的 .xs 镜像也遵守这份 ABI。
//! R1 可用 no_std Rust cdylib 构建线镜像。
//!
//! 约束（对应论文的 context 范式）：
//! - v4 的交互通过 [`HostApi`]，v5 通过 [`v5::Host`]。操作包括取依赖、提供依赖、分配内存、登记效应、登记工具。
//! - 线不持有带析构的全局状态；内存一律向宿主的内存区申请，卸载时整块回收。
//! - 唯一入口 `x_strand_v0` 返回以 [`StrandDesc`] 开头的静态描述符。调用前须读取版本。
//! - 线和宿主之间的函数指针一律写 `extern "win64"`。`.xs` 的机器码在所有系统上都用 Win64 调用约定，
//!   `extern "C"` 只在 Windows 上与它相同。
//!
//! 本 crate 是 no_std 的：线镜像不链接任何运行库。

#![no_std]

pub mod v5;
pub mod v6;

use core::ffi::c_void;

/// v1：needs / gives 从裸字符串改为带接口描述（结构指纹）的 [`Port`]。
/// v2：`HostApi` 增加 `offer`（先出草稿、凭许可提交的工具）。
/// v3：分步激活。`activate` 每次只走一步（论文的 L-Iter），状态保存在宿主分配的帧里；
///     `HostApi` 增加 `waker` / `wake`。
/// v4：线镜像使用入口 x_strand_v0 和 StrandDesc，布局与 v3 一致。
/// Rust 线宏使用此值，XIR 后端默认使用 [`v5::VERSION`]。
pub const ABI_VERSION: u32 = 4;
/// 线导出的入口符号（以 NUL 结尾，供 GetProcAddress 使用）。
pub const ENTRY_SYMBOL: &[u8] = b"x_strand_v0\0";

pub const OK: i32 = 0;

/// `activate` 的返回值：激活完成（论文 L-Finish）。与 [`OK`] 相同。
pub const DONE: i32 = 0;
/// 走完一步，还有下一步：宿主在合适的时候再调用一次（论文 L-Iter）。
pub const YIELD: i32 = 1;
/// 在等外部事件：宿主不会再调用，直到有人用本次激活的令牌调用 `wake`。
pub const PENDING: i32 = 2;
/// 访问了头部没有声明的依赖。在 X 里这是编译错误，R1 由运行时拦截。
pub const ERR_UNDECLARED: i32 = -1;
/// 依赖已声明但当前没有提供方（只会出现在可选依赖上）。
pub const ERR_UNAVAILABLE: i32 = -2;
/// 提供了头部 `gives` 里没有的 key。
pub const ERR_NOT_GIVEN: i32 = -3;
/// key 或工具名重复。
pub const ERR_DUPLICATE: i32 = -4;
pub const ERR_OOM: i32 = -5;
/// 线代码发生了 panic 或硬件异常，被运行时拦下。
pub const ERR_FAULT: i32 = -6;
/// 线取用或提供依赖时使用的接口类型，与头部声明的接口不兼容。
pub const ERR_IFACE: i32 = -7;
/// 提交时目标已经变了（修订号与草稿所依据的不同）。
pub const ERR_CONFLICT: i32 = -8;
/// 交给宿主的指针无效（读写不了，或代码指针不在本线镜像里）。线随后被判故障。
pub const ERR_BAD_POINTER: i32 = -9;
/// `ctx` 不是本线程上正在进行的那一步激活（伪造的、过期的、或在别的线程上）。
pub const ERR_BAD_CTX: i32 = -10;
/// 调用宿主时剩余栈不够（多半是线递归太深）。线随后被判故障。
pub const ERR_STACK: i32 = -11;

/// 线 panic 时放在 rax 里的标记（"XPANIC!!"），其余寄存器携带位置与消息：
/// rcx/rdx = 文件名指针/长度，r8 = 行号，r9/r10 = 消息指针/长度，随后执行 `ud2`。
pub const PANIC_MAGIC: u64 = 0x5850_414E_4943_2121;

/// 跨 ABI 传递的字符串切片（UTF-8，不以 NUL 结尾）。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct XStr {
    pub ptr: *const u8,
    pub len: usize,
}

unsafe impl Sync for XStr {}
unsafe impl Send for XStr {}

impl XStr {
    pub const fn new(s: &'static str) -> Self {
        XStr {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }

    pub fn borrowed(s: &str) -> Self {
        XStr {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }

    /// # Safety
    /// 指针必须指向有效的 UTF-8，并在返回的引用存活期间保持有效。
    pub unsafe fn as_str<'a>(self) -> &'a str {
        core::str::from_utf8_unchecked(core::slice::from_raw_parts(self.ptr, self.len))
    }
}

/// 逆操作：卸载时由运行时按 LIFO 调用。
pub type InverseFn = extern "win64" fn(data: *mut c_void);
/// 工具入口：R1 的工具签名先固定为 i64 -> i64。
pub type ToolFn = extern "win64" fn(data: *mut c_void, arg: i64) -> i64;

/// 草稿函数的输出：宿主提供缓冲区，线把预览结果写进去，并报告它依据的目标修订号。
#[repr(C)]
pub struct DraftOut {
    /// 草稿依据的目标修订号；提交时目标必须仍是这个修订号。
    pub basis: u64,
    pub buf: *mut u8,
    pub cap: usize,
    pub len: usize,
}

/// 出草稿：只读目标、只写宿主给的缓冲区，不得有任何对外效应（X 编译器会强制这一点）。
pub type DraftFn = extern "win64" fn(data: *mut c_void, arg: i64, out: *mut DraftOut) -> i32;
/// 提交：把宿主保存的那份草稿原样应用到目标上，目标修订号不等于 `basis` 就返回 [`ERR_CONFLICT`]。
/// 成功时返回目标的新修订号（≥ 0）。
pub type ApplyFn =
    extern "win64" fn(data: *mut c_void, basis: u64, buf: *const u8, len: usize) -> i64;

/// 宿主在一次激活期间交给线的能力表（论文里的隐式 context）。
#[repr(C)]
pub struct HostApi {
    pub ctx: *mut c_void,
    /// 读取已声明的依赖；结果来自激活时提交的 committed view。
    /// `want` 是线打算按哪个接口去读；它必须是头部声明接口的前缀。
    pub get: extern "win64" fn(
        ctx: *mut c_void,
        key: XStr,
        want: *const IfaceDesc,
        out: *mut *const c_void,
    ) -> i32,
    /// 提供一个 key（provision 效应，逆操作由运行时自动登记为撤回）。
    /// `iface` 是值的实际接口；它必须等于或扩展头部声明的接口。
    pub provide: extern "win64" fn(
        ctx: *mut c_void,
        key: XStr,
        iface: *const IfaceDesc,
        value: *const c_void,
    ) -> i32,
    /// 从本线的内存区分配；卸载时整块回收，不会调用析构。
    pub alloc: extern "win64" fn(ctx: *mut c_void, size: usize, align: usize) -> *mut u8,
    /// 登记一个自定义原子效应的逆操作（X 语法里的 `undo`）。
    pub effect: extern "win64" fn(ctx: *mut c_void, inverse: InverseFn, data: *mut c_void),
    /// 登记工具（效应，逆操作由运行时自动登记为注销，并等待在途调用结束）。
    pub tool: extern "win64" fn(ctx: *mut c_void, name: XStr, f: ToolFn, data: *mut c_void) -> i32,
    pub log: extern "win64" fn(ctx: *mut c_void, msg: XStr),
    /// 登记一个"先出草稿、凭许可提交"的工具（Codex 方案的 `offer` + `draft`）。
    /// 逆操作与普通工具相同：注销并等待在途调用结束。
    pub offer: extern "win64" fn(
        ctx: *mut c_void,
        name: XStr,
        draft: DraftFn,
        apply: ApplyFn,
        data: *mut c_void,
    ) -> i32,
    /// 本次激活（论文的一个 episode）的唤醒令牌。把它交给要等的事件源。
    pub waker: extern "win64" fn(ctx: *mut c_void) -> u64,
    /// 唤醒：任何线程、任何时候都可以调用，不需要 ctx。过期令牌（那次激活已结束）被忽略。
    /// 这是宿主函数，地址在进程生命期内有效，线可以保存下来稍后调用。
    pub wake: extern "win64" fn(token: u64),
}

/// 线的静态描述：名字、依赖规格 R、提供 P、激活入口（效应函数）。
#[repr(C)]
pub struct StrandDesc {
    pub abi_version: u32,
    pub name: XStr,
    /// 以 `?` 结尾的 key 表示可选依赖。
    pub needs: *const Port,
    pub needs_len: usize,
    pub gives: *const Port,
    pub gives_len: usize,
    /// 激活帧的大小与对齐。帧在 L-Begin 时由宿主在本线内存区里分配并清零，
    /// 整个激活期间保持不变——这就是 X 编译器为效应块生成的状态机的"栈帧"。
    pub frame_size: usize,
    pub frame_align: usize,
    /// 走一步激活；返回 [`DONE`]、[`YIELD`]、[`PENDING`] 或负的错误码。
    pub activate: extern "win64" fn(host: &HostApi, frame: *mut u8) -> i32,
}

unsafe impl Sync for StrandDesc {}

/// 线侧的便捷包装。
#[derive(Clone, Copy)]
pub struct Host<'a> {
    api: &'a HostApi,
}

fn check(rc: i32) -> Result<(), i32> {
    if rc == OK {
        Ok(())
    } else {
        Err(rc)
    }
}

impl<'a> Host<'a> {
    pub fn new(api: &'a HostApi) -> Self {
        Host { api }
    }

    /// 底层能力表（测试"不守规矩的线"用；正常线不需要）。
    pub fn raw(&self) -> &'a HostApi {
        self.api
    }

    /// 取依赖。返回的引用指向提供方的内存：论文定理 70 保证提供方
    /// 在本线完全卸载之前不会撤回，所以可以直接以裸指针形式长期持有。
    pub fn need<T: Iface>(&self, key: &str) -> Result<&'a T, i32> {
        let mut out: *const c_void = core::ptr::null();
        check((self.api.get)(
            self.api.ctx,
            XStr::borrowed(key),
            T::DESC,
            &mut out,
        ))?;
        Ok(unsafe { &*(out as *const T) })
    }

    pub fn provide<T: Iface>(&self, key: &str, value: *const T) -> Result<(), i32> {
        check((self.api.provide)(
            self.api.ctx,
            XStr::borrowed(key),
            T::DESC,
            value as *const c_void,
        ))
    }

    /// 在本线内存区里放一个值。注意：`T` 的析构永远不会执行。
    pub fn alloc<T>(&self, value: T) -> Result<&'a mut T, i32> {
        let size = core::mem::size_of::<T>().max(1);
        let p = (self.api.alloc)(self.api.ctx, size, core::mem::align_of::<T>()) as *mut T;
        if p.is_null() {
            return Err(ERR_OOM);
        }
        unsafe {
            p.write(value);
            Ok(&mut *p)
        }
    }

    pub fn effect(&self, inverse: InverseFn, data: *mut c_void) {
        (self.api.effect)(self.api.ctx, inverse, data)
    }

    pub fn tool(&self, name: &str, f: ToolFn, data: *mut c_void) -> Result<(), i32> {
        check((self.api.tool)(self.api.ctx, XStr::borrowed(name), f, data))
    }

    pub fn offer(
        &self,
        name: &str,
        draft: DraftFn,
        apply: ApplyFn,
        data: *mut c_void,
    ) -> Result<(), i32> {
        check((self.api.offer)(
            self.api.ctx,
            XStr::borrowed(name),
            draft,
            apply,
            data,
        ))
    }

    /// 本次激活的唤醒令牌。
    pub fn waker(&self) -> u64 {
        (self.api.waker)(self.api.ctx)
    }

    /// 宿主的唤醒函数（可以保存下来，在别的线程、稍后调用）。
    pub fn wake_fn(&self) -> extern "win64" fn(u64) {
        self.api.wake
    }

    pub fn log(&self, msg: &str) {
        (self.api.log)(self.api.ctx, XStr::borrowed(msg))
    }
}

/// 分步激活中一步的结果。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Poll {
    /// 激活完成。
    Done,
    /// 走完一步，还有下一步。
    Yield,
    /// 在等外部事件，等 `wake` 之后再继续。
    Pending,
}

/// 声明一根线并导出入口符号。
///
/// 一步完成的激活：
/// ```ignore
/// x_abi::strand!(name: "bumper", needs: ["counter": Counter], gives: [], activate: activate);
/// fn activate(h: x_abi::Host) -> Result<(), i32> { Ok(()) }
/// ```
///
/// 分步激活（状态机，状态放在帧里；帧由宿主清零，所以 `F` 全零必须是合法初值）：
/// ```ignore
/// x_abi::strand!(name: "w", needs: [...], gives: [], step: step, frame: Frame);
/// fn step(h: x_abi::Host, f: &mut Frame) -> Result<x_abi::Poll, i32> { ... }
/// ```
#[macro_export]
macro_rules! strand {
    (name: $name:expr,
     needs: [$($nk:literal : $nt:ty),* $(,)?],
     gives: [$($gk:literal : $gt:ty),* $(,)?],
     activate: $act:path $(,)?) => {
        extern "win64" fn __x_activate(api: &$crate::HostApi, _frame: *mut u8) -> i32 {
            match $act($crate::Host::new(api)) {
                Ok(()) => $crate::DONE,
                Err(e) => e,
            }
        }
        $crate::strand!(@emit $name, [$($nk : $nt),*], [$($gk : $gt),*], 0, 1);
    };
    (name: $name:expr,
     needs: [$($nk:literal : $nt:ty),* $(,)?],
     gives: [$($gk:literal : $gt:ty),* $(,)?],
     step: $st:path, frame: $F:ty $(,)?) => {
        extern "win64" fn __x_activate(api: &$crate::HostApi, frame: *mut u8) -> i32 {
            let frame = unsafe { &mut *(frame as *mut $F) };
            match $st($crate::Host::new(api), frame) {
                Ok($crate::Poll::Done) => $crate::DONE,
                Ok($crate::Poll::Yield) => $crate::YIELD,
                Ok($crate::Poll::Pending) => $crate::PENDING,
                Err(e) => e,
            }
        }
        $crate::strand!(@emit $name, [$($nk : $nt),*], [$($gk : $gt),*],
            // 即使状态机没有字段，&mut Frame 也必须非空且对齐。
            match ::core::mem::size_of::<$F>() { 0 => 1, n => n }, ::core::mem::align_of::<$F>());
    };
    (@emit $name:expr, [$($nk:literal : $nt:ty),*], [$($gk:literal : $gt:ty),*], $fsize:expr, $falign:expr) => {
        const __X_NEEDS: &[$crate::Port] =
            &[$($crate::Port { key: $crate::XStr::new($nk), iface: <$nt as $crate::Iface>::DESC }),*];
        const __X_GIVES: &[$crate::Port] =
            &[$($crate::Port { key: $crate::XStr::new($gk), iface: <$gt as $crate::Iface>::DESC }),*];

        static __X_DESC: $crate::StrandDesc = $crate::StrandDesc {
            abi_version: $crate::ABI_VERSION,
            name: $crate::XStr::new($name),
            needs: __X_NEEDS.as_ptr(),
            needs_len: __X_NEEDS.len(),
            gives: __X_GIVES.as_ptr(),
            gives_len: __X_GIVES.len(),
            frame_size: $fsize,
            frame_align: $falign,
            activate: __x_activate,
        };

        #[no_mangle]
        pub extern "win64" fn x_strand_v0() -> *const $crate::StrandDesc {
            &__X_DESC
        }
    };
}

// ---------------------------------------------------------------------------
// 接口结构指纹
//
// 依赖的 key 不再只是一个字符串：每个 needs / gives 条目都带一份接口描述。
// 描述由"名义名 + 主版本 + 逐字段（名字、类型、偏移、大小）"组成，
// 指纹是对这串内容做的 128 位哈希（FNV-1a-128，按字段逐步累积）。
//
// - 名义名和主版本进哈希：结构相同、含义不同的接口（Counter 与 Gauge）不会误接。
// - 偏移和大小进哈希：同名接口在两边编译出不同布局（接口漂移）会被发现。
// - 指纹是一条链：chain[i] 是前 i+1 个字段的指纹。消费方需要 n 个字段时，
//   只要提供方的 chain[n-1] 与消费方的相等就能接上——这就是宽度子类型：
//   次版本只在末尾追加字段，旧消费方照样能用。
// - 这不是安全机制（线可以谎报），而是防"无意的不一致"；哈希不需要抗碰撞攻击。
// ---------------------------------------------------------------------------

/// 128 位结构指纹。
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fingerprint {
    pub lo: u64,
    pub hi: u64,
}

impl Fingerprint {
    pub const ZERO: Fingerprint = Fingerprint { lo: 0, hi: 0 };

    pub const fn from_u128(h: u128) -> Self {
        Fingerprint {
            lo: h as u64,
            hi: (h >> 64) as u64,
        }
    }
}

const FNV_OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

const fn fold_bytes(mut h: u128, b: &[u8]) -> u128 {
    let mut i = 0;
    while i < b.len() {
        h = (h ^ b[i] as u128).wrapping_mul(FNV_PRIME);
        i += 1;
    }
    h
}

const fn fold_u64(h: u128, v: u64) -> u128 {
    fold_bytes(h, &v.to_le_bytes())
}

/// 字符串带长度前缀，避免拼接歧义（"ab"+"c" 与 "a"+"bc"）。
const fn fold_str(h: u128, s: &str) -> u128 {
    fold_bytes(fold_u64(h, s.len() as u64), s.as_bytes())
}

/// 指纹链的起点：名义名与主版本。
pub const fn fp_start(name: &str, major: u32) -> u128 {
    fold_u64(
        fold_str(fold_str(FNV_OFFSET, "x.iface/1"), name),
        major as u64,
    )
}

/// 把一个字段并入指纹。
pub const fn fp_field(h: u128, name: &str, ty: &str, offset: usize, size: usize) -> u128 {
    fold_u64(
        fold_u64(fold_str(fold_str(h, name), ty), offset as u64),
        size as u64,
    )
}

/// 接口里的一个字段。
#[repr(C)]
pub struct FieldDesc {
    pub name: XStr,
    /// 类型的规范文本。R1 由 Rust 的 `stringify!` 生成；X 编译器会输出规范化的类型。
    pub ty: XStr,
    pub offset: usize,
    pub size: usize,
}

/// 接口描述：名义名、主版本、字段表和指纹链（`chain[i]` 覆盖前 i+1 个字段）。
#[repr(C)]
pub struct IfaceDesc {
    pub name: XStr,
    pub major: u32,
    pub fields: *const FieldDesc,
    pub chain: *const Fingerprint,
    pub len: usize,
}

unsafe impl Sync for IfaceDesc {}

/// 线头部的一个依赖或提供：key 加接口。
#[repr(C)]
pub struct Port {
    pub key: XStr,
    pub iface: *const IfaceDesc,
}

unsafe impl Sync for Port {}

/// 能作为依赖值的接口类型。只应由 [`iface!`] 实现。
///
/// # Safety
/// `DESC` 必须如实描述 `Self` 的 `repr(C)` 布局。
pub unsafe trait Iface {
    const DESC: &'static IfaceDesc;
}

/// 定义一个接口类型，同时生成它的描述和指纹链。
///
/// ```ignore
/// x_abi::iface! {
///     pub struct Counter = "x.Counter" @ 1 {
///         pub this: *mut c_void,
///         pub incr: extern "win64" fn(*mut c_void, i64) -> i64,
///     }
/// }
/// ```
///
/// 兼容规则：同名同主版本，只在末尾追加字段，就是兼容的次版本。
#[macro_export]
macro_rules! iface {
    (
        $(#[$m:meta])*
        $vis:vis struct $T:ident = $name:literal @ $major:literal {
            $( $(#[$fm:meta])* $fvis:vis $f:ident : $ty:ty ),+ $(,)?
        }
    ) => {
        $(#[$m])*
        #[repr(C)]
        $vis struct $T { $( $(#[$fm])* $fvis $f : $ty ),+ }

        unsafe impl $crate::Iface for $T {
            const DESC: &'static $crate::IfaceDesc = {
                const N: usize = <[&str]>::len(&[$(stringify!($f)),+]);
                static FIELDS: [$crate::FieldDesc; N] = [$($crate::FieldDesc {
                    name: $crate::XStr::new(stringify!($f)),
                    ty: $crate::XStr::new(stringify!($ty)),
                    offset: ::core::mem::offset_of!($T, $f),
                    size: ::core::mem::size_of::<$ty>(),
                }),+];
                static CHAIN: [$crate::Fingerprint; N] = {
                    let mut out = [$crate::Fingerprint::ZERO; N];
                    let mut h = $crate::fp_start($name, $major);
                    let mut i = 0;
                    $(
                        h = $crate::fp_field(
                            h,
                            stringify!($f),
                            stringify!($ty),
                            ::core::mem::offset_of!($T, $f),
                            ::core::mem::size_of::<$ty>(),
                        );
                        out[i] = $crate::Fingerprint::from_u128(h);
                        i += 1;
                    )+
                    let _ = i;
                    out
                };
                static DESC: $crate::IfaceDesc = $crate::IfaceDesc {
                    name: $crate::XStr::new($name),
                    major: $major,
                    fields: FIELDS.as_ptr(),
                    chain: CHAIN.as_ptr(),
                    len: N,
                };
                &DESC
            };
        }
    };
}

/// Rust 参考镜像用到的共享接口类型。将来由 X 编译器从接口声明生成。
pub mod ifaces {
    use core::ffi::c_void;

    crate::iface! {
        /// `counter` key 背后的接口。
        pub struct Counter = "x.Counter" @ 1 {
            pub this: *mut c_void,
            pub version: u32,
            pub incr: extern "win64" fn(*mut c_void, i64) -> i64,
            pub get: extern "win64" fn(*mut c_void) -> i64,
        }
    }

    crate::iface! {
        /// `x.Counter@1` 的次版本：在末尾追加了 `reset`。旧消费方（只认前 4 个字段）照样能接。
        pub struct CounterPlus = "x.Counter" @ 1 {
            pub this: *mut c_void,
            pub version: u32,
            pub incr: extern "win64" fn(*mut c_void, i64) -> i64,
            pub get: extern "win64" fn(*mut c_void) -> i64,
            pub reset: extern "win64" fn(*mut c_void) -> i64,
        }
    }

    crate::iface! {
        /// `x.Counter` 的第 2 个主版本：`incr` 多了一个参数，是破坏性变更。
        /// 只装 v2 提供方或只装 v2 消费方都接不上，只能在一个事务里一起换。
        pub struct CounterV2 = "x.Counter" @ 2 {
            pub this: *mut c_void,
            pub version: u32,
            /// incr(by, times)：加 by × times。
            pub incr: extern "win64" fn(*mut c_void, i64, i64) -> i64,
            pub get: extern "win64" fn(*mut c_void) -> i64,
        }
    }

    crate::iface! {
        /// 与 Counter 结构完全相同、含义不同的接口：用来验证名义名参与指纹。
        pub struct Gauge = "x.Gauge" @ 1 {
            pub this: *mut c_void,
            pub version: u32,
            pub incr: extern "win64" fn(*mut c_void, i64) -> i64,
            pub get: extern "win64" fn(*mut c_void) -> i64,
        }
    }

    crate::iface! {
        /// 一块灰度画布（对应 Codex 方案的 `Canvas.Gray8@1`）。每次修改都让修订号加一。
        pub struct Canvas = "x.Canvas" @ 1 {
            pub this: *mut c_void,
            pub len: extern "win64" fn(*mut c_void) -> usize,
            /// 把像素拷到 `out`（至少 `len` 字节），返回拷贝时的修订号。
            pub read: extern "win64" fn(*mut c_void, *mut u8) -> u64,
            /// 只有当前修订号等于 `basis` 时才写入；返回新修订号，否则返回 ERR_CONFLICT。
            pub write_if: extern "win64" fn(*mut c_void, u64, *const u8, usize) -> i64,
        }
    }

    crate::iface! {
        /// 一道闸门：异步激活等待的外部事件（模拟 I/O 完成、审批结果）。
        pub struct Gate = "x.Gate" @ 1 {
            pub this: *mut c_void,
            /// 开着返回 1；拒绝返回 -1；关着返回 0，并记下令牌，开或拒时用 `wake` 唤醒它。
            pub poll: extern "win64" fn(*mut c_void, u64, extern "win64" fn(u64)) -> i32,
        }
    }

    crate::iface! {
        /// 只用来占位的标记接口（环检测测试用）。
        pub struct Marker = "x.Marker" @ 1 {
            pub tag: u8,
        }
    }

    impl Counter {
        pub fn incr(&self, by: i64) -> i64 {
            (self.incr)(self.this, by)
        }

        pub fn get(&self) -> i64 {
            (self.get)(self.this)
        }
    }

    impl CounterPlus {
        pub fn incr(&self, by: i64) -> i64 {
            (self.incr)(self.this, by)
        }

        pub fn get(&self) -> i64 {
            (self.get)(self.this)
        }

        pub fn reset(&self) -> i64 {
            (self.reset)(self.this)
        }
    }
}
