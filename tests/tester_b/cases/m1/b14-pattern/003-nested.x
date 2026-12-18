// case: 分支的参数里还可以再写分支
// stage: syntax
// expect: ok
fn f(result: Result) -> I64 {
    return match result {
        err(not_found(p)) => 1
        ok(value) => value
    }
}
