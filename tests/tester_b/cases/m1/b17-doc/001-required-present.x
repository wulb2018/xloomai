// case: 必须写文档的声明都写了文档
// stage: syntax
// expect: ok
/// 计数服务。
interface Count @1 {
    fn value() -> I64
}

/// 参数区。
membrane Engine @1 {
    from shared "portal"
    field fps: F32 at 0 read
}

/// 一条线。
strand Demo @1 {
    /// 对外的服务。
    give count: Count@1
    /// 读出当前值。
    tool current() -> I64 {
        return 1
    }
}

/// 公开的记录。
pub record Config {
    name: String
}

/// 公开的函数。
pub fn load() -> I64 {
    return 1
}
