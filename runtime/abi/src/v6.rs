//! v6 沿用 v5 的物理布局，新增表项和宿主操作。所有地址在镜像内重定位。
pub use crate::v5::{Args, Descriptor, Host, Row, Step};
pub const VERSION: u32 = 6;
/// 每张表恰好一项，flags 位 0 表示无状态。
pub const FEATURES: u32 = 7;
/// key 为函数名，flags 为用途，a/b 为帧大小及对齐，entry 为机器码首地址。
pub const FUNCTION: u32 = 8;
pub const ENTRY: u32 = 1;
pub const BRANCH: u32 = 2;
pub const THUNK: u32 = 3;
pub const STEP_CALL: u32 = 4;
pub const STEP_BRANCH: u32 = 5;
pub const STEP_BODY: u32 = 6;
pub const EXTRA_OPS: &[&str] = &[
    "hold",
    "hold_end",
    "call.wait",
    "act.wait",
    "pay.wait",
    "together.wait",
    "sleep.wait",
    "trial_undo.wait",
];

pub fn opcode(name: &str) -> Option<usize> {
    crate::v5::OPS
        .iter()
        .chain(EXTRA_OPS)
        .position(|n| *n == name)
}
pub fn operation(version: u32, n: usize) -> Option<&'static str> {
    crate::v5::OPS
        .get(n)
        .or_else(|| {
            if version == VERSION {
                EXTRA_OPS.get(n.checked_sub(crate::v5::OPS.len())?)
            } else {
                None
            }
        })
        .copied()
}
