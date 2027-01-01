//! v6 沿用 v5 的物理布局，新增表项和宿主操作。所有地址在镜像内重定位。
pub use crate::v5::{Args, Descriptor, Host, Row, Step};
pub const VERSION: u32 = 6;
/// 每张表恰好一项，flags 位 0 表示无状态。
pub const FEATURES: u32 = 7;
/// key 为函数名，flags 为用途，a/b 为帧大小及对齐，entry 为机器码首地址。
pub const FUNCTION: u32 = 8;
/// key 为字段名，value 为规范类型、NUL 和结构文本。a/b 为值和标志偏移，entry/apply 为 out/in。
pub const KEEP: u32 = 9;
/// key 为字段名，value 为旧结构文本，entry 为迁移入口。
pub const MIGRATE: u32 = 10;
/// key 为调用方获准访问的主机模式。
pub const NET: u32 = 11;
/// key 为监听地址，value 为 std.net.Handler@1 的 give 键。
pub const LISTEN: u32 = 12;
/// 测试单元的完整声明（不含函数体）及按序号排列的测试入口。
pub const TEST_UNIT: u32 = 13;
pub const TEST_ENTRY: u32 = 14;
/// key 为调用方要用的、由宿主保管的 key 的名字。
pub const KEY: u32 = 15;
/// 源码位置，最多一项。key 为各个源文件的路径，用换行隔开；value 不是文本，是按 8 对齐的表：
///
/// - `u32` 函数个数，`u32` 0；
/// - 每个函数的机器码首地址，`u64`；
/// - 每个函数的那一段从表的哪里开始，`u32`，从小到大。到下一段或者表尾为止；
/// - 各段。一段是一串变化，每个数都是 LEB128：先是 `离上一次变化多少字节 * 2 + 知不知道位置`；
///   知道时再有 `行号的增减（zigzag）* 2 + 换没换文件`；换了文件时再有文件编号。
///   开头的文件是 0，行号是 0。
pub const LINES: u32 = 16;
/// key 为字段名，value 为规范类型，a 为值在状态区里的偏移。只有给 `x test` 编译时才有，测试宿主用它读字段。
pub const STATE: u32 = 17;
/// key 为写了 `many` 的提供键（xir.md 7.9）。写了 `many` 的依赖在 NEED 行的 flags 里是 4。
pub const MANY: u32 = 18;
/// 镜像旁边那份工具说明（`单元名.tools.json`）的摘要，最多一项，没有工具的线不写。
/// key 固定为 [`TOOL_DOC_KEY`]，value 是文件全部原始字节的 SHA-256，64 个小写十六进制字符。
/// 只用来认出说明和镜像是不是同一次编译产生的，不证明来源可信。
pub const TOOL_DOC: u32 = 19;
pub const TOOL_DOC_KEY: &str = "sha256";
pub const ENTRY: u32 = 1;
pub const BRANCH: u32 = 2;
pub const THUNK: u32 = 3;
pub const STEP_CALL: u32 = 4;
pub const STEP_BRANCH: u32 = 5;
pub const STEP_BODY: u32 = 6;
/// 已发布的 v6 专用区间。保持位置和长度不变。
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

/// v5 和 v6 都能使用的扩展。此段已冻结，后面的 v6 操作号依赖其长度。
pub const SHARED_OPS: &[&str] = &[
    "native.math_sqrt",
    "native.math_exp",
    "native.math_ln",
    "native.math_log10",
    "native.math_sin",
    "native.math_cos",
    "native.math_tan",
    "native.math_abs",
    "native.math_pow",
    "native.math_atan2",
    "native.text_float_ok",
    "native.text_float_of",
    "native.time_now_ns",
    "native.time_mono_ns",
];

/// 仅 v6，追加在 T3 的共享区间之后，避免重排旧镜像的操作号。
const V6_APPEND: &[&str] = &[
    "now",
    "mono",
    "native.text_utf8_ok",
    "native.text_decode_lossy",
    "weave",
    "weave.wait",
    "remove",
    "remove.wait",
    "tool",
    "tool.wait",
    "serve",
    "serve.wait",
    "tool_json",
    "tool_json.wait",
    "expect_fail",
    "reweave",
    "reweave_error",
    "field_wait",
    "field_wait.wait",
    "replace.wait",
    "native.date_offset_at",
    "native.random_system_seed",
    "native.hash_sha256",
    "native.hash_hmac_sha256",
    "loop",
    "draft",
    "draft.wait",
    "approve",
    "approve.wait",
    "owner_enter",
    "owner_next",
    "owner_leave",
    "owner_keep",
    "owner_undo",
    "fresh",
    "plug.wait",
    "inserted",
    "many",
    "many_next",
    "many_end",
    "many_call",
    "many_call.wait",
    "native.text_is_letter",
    "native.text_is_digit",
    "native.text_is_space",
    "native.text_is_upper",
    "native.text_is_lower",
    "native.text_graphemes",
    "native.text_normalize",
];

/// 编译时也能算。
pub const fn opcode(name: &str) -> Option<usize> {
    let tables = [crate::v5::OPS, EXTRA_OPS, SHARED_OPS, V6_APPEND];
    let (mut table, mut before) = (0, 0);
    while table < tables.len() {
        let mut i = 0;
        while i < tables[table].len() {
            if same(tables[table][i].as_bytes(), name.as_bytes()) {
                return Some(before + i);
            }
            i += 1;
        }
        before += tables[table].len();
        table += 1;
    }
    None
}
const fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}
pub fn operation(version: u32, n: usize) -> Option<&'static str> {
    if let Some(&op) = crate::v5::OPS.get(n) {
        return Some(op);
    }
    let index = n - crate::v5::OPS.len();
    if index < EXTRA_OPS.len() {
        return (version == VERSION).then_some(EXTRA_OPS[index]);
    }
    let index = index - EXTRA_OPS.len();
    if index < SHARED_OPS.len() {
        return Some(SHARED_OPS[index]);
    }
    if version != VERSION {
        return None;
    }
    V6_APPEND.get(index - SHARED_OPS.len()).copied()
}
