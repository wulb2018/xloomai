// case: 001-valid-remote
// stage: types
// expect: ok

/// 合法 remote 接口，含 uses fire。
pub interface S @1 remote {
    /// 远程查询。
    fn query(remote: String) -> String
    /// 远程副作用。
    fn notify(msg: String) -> Unit uses fire
}

/// 普通非 remote 接口可含 act 与 uses pay。
pub interface LocalOnly @1 {
    /// 可逆动作。
    act touch(n: I64) -> I64
    /// 计费函数。
    fn ask(q: String) -> String uses pay
}

/// remote 作字段名。
record Box {
    /// 字段。
    remote: I64
}

fn remote(v: I64) -> I64 {
    const b = Box { remote: v }
    return b.remote
}
