// case: const 的 else 可以绑定错误
// stage: syntax
// expect: ok
fn f() -> I64 {
    const parsed = parse_int(text: "42") else |e| {
        return 0
    }
    return parsed
}
