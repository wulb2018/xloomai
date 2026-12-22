//! ABI v5。保留 v4 头部的物理布局。版本为 5 时 activate 的第一个参数是 *mut Host，
//! 禁止用 v4 的 HostApi 调用。所有指针宽度和描述符均按 Win64 布局。
use super::{StrandDesc, XStr};
use core::sync::atomic::AtomicU32;

pub const VERSION: u32 = 5;

#[repr(C)]
pub struct Descriptor {
    pub base: StrandDesc,
    pub version: u32,
    pub state_size: usize,
    pub state_align: usize,
    pub types: XStr,
    pub rows: *const Row,
    pub count: usize,
}

/// 只读扩展表。代码地址在校验之前按整数读取。
#[repr(C)]
pub struct Row {
    pub kind: u32,
    pub flags: u32,
    pub key: XStr,
    pub value: XStr,
    pub a: usize,
    pub b: usize,
    pub entry: usize,
    pub apply: usize,
}

// key / value / a / b / flags
pub const NEED: u32 = 1; // 依赖键 / 目标名 / 主版本 / 0 / 位 0 可选，位 1 膜
pub const ACT: u32 = 2; // 依赖键 / 成员名
pub const DURING: u32 = 3; // 以空格连接的路径 / 空 / 帧大小 / 对齐
pub const TOOL: u32 = 4; // 名字 / 规范签名 / 0 / 0 / 位 0 为 preview
pub const SOURCE: u32 = 5; // 膜依赖键 / 共享区名
pub const FIELD: u32 = 6; // 键.字段 / 类型 / 偏移 / 字段序号 / 位 0 可写，位 1 叠加，位 2 占用

/// 每个参数占一个机器字。浮点数按位传递。成功时前两个字可用于返回结果。
/// 非零状态要求生成代码立即陷入，宿主在最近的调用边界区分断线与取消。
pub type Args = [u64; 6];
#[repr(C)]
pub struct Host {
    pub dispatch: extern "win64" fn(*mut Host, u32, *mut Args) -> i32,
    /// 不为 0 时，正在循环的 v6 代码调用一次 `loop`，问要不要停。别的线程会写它。
    pub tick: AtomicU32,
}

pub type Step = extern "win64" fn(*mut Host, usize) -> i32;
pub type Entry = extern "win64" fn(*mut Host, usize, usize, usize) -> i32;
pub type Branch = extern "win64" fn(*mut Host, usize, u64) -> i32;

/// 初始操作号等于下标。此表已冻结，后续共享操作在 v6::SHARED_OPS 追加。
pub const OPS: &[&str] = &[
    "state",
    "owner_strand",
    "owner_call",
    "owner_new",
    "owner_free",
    "alloc",
    "free",
    "log",
    "report",
    "provide",
    "call",
    "act",
    "undo",
    "after_quiet",
    "trial",
    "trial_ok",
    "trial_undo",
    "together",
    "pay",
    "sleep",
    "timer",
    "field_read",
    "field_write",
    "fail",
    "cancel",
    "native.fmt_f32",
    "native.fmt_f64",
    "native.str_trim",
    "native.str_upper",
    "native.str_lower",
    "charge",
    "std.fmt.f32",
    "std.text.concat3",
];
