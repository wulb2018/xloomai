//! 预置名字与标准库模块名单（spec/modules.md 第 2.2、5 节）。

pub const TYPES: &[&str] = &[
    "Bool", "I8", "I16", "I32", "I64", "U8", "U16", "U32", "U64", "F32", "F64", "Char", "String", "Bytes", "Unit",
    "Duration", "Tokens", "List", "Map", "Option", "Result", "RangeErr", "OverBudget", "Preview",
];

pub const VALUES: &[&str] = &["some", "none", "ok", "err", "log", "fail", "copy", "widen", "narrow", "wrap_to", "round", "floor", "ceil", "trunc"];

/// 预置类型 `Option`、`Result` 的分支。
pub const VARIANTS: &[&str] = &["some", "none", "ok", "err"];

/// 标准库模块的名字，用在提示里。和 stdlib.rs 的表要一致，那里有测试。
pub const STD_MODULES: &[&str] = &["text", "collections", "math", "bigint", "decimal", "fs", "time", "date", "random", "encode", "hash", "csv", "io", "json", "net", "testing", "upgrade", "project", "process", "system", "os", "window", "ipc", "jobs", "gui", "web", "vault", "voice", "release", "slots", "admin", "devices", "graphics", "media", "args", "cli"];

pub fn is_type(name: &str) -> bool {
    TYPES.contains(&name)
}

pub fn is_value(name: &str) -> bool {
    VALUES.contains(&name)
}

pub fn contains(name: &str) -> bool {
    is_type(name) || is_value(name)
}
