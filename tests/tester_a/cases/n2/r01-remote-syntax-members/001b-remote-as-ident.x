// case: 001b-remote-as-ident
// stage: types
// expect: ok

/// remote 作参数和局部变量名。
fn use_param(remote: I64) -> I64 {
    return remote
}

fn use_local() -> I64 {
    const remote = 42
    return remote
}
