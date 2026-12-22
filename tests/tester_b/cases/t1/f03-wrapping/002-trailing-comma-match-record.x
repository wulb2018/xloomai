// case: 002-trailing-comma-match-record
// stage: fmt
// expect: ok

/// 末尾逗号、within 预算逗号、lambda 参数逗号、末项 match 与记录字面量折行。
fn wrap_specials(xs: List[Option[String]]) -> I64 {
    const single = f(a: 1, b: 2,)
    const names = xs.map(f: |x| match x {
        none => "无"
        some(v) => v
    })
    const non_last = pair(a: match xs[0] {
        none => "a"
        some(v) => v
    }, b: 1)
    const rec = Box { inner: Inner {
        x: 1,
        y: 2,
    } }
    const with_pay = call(
        a: pay work() within 1s, 100tok,
        b: |u, v| u + v,
    )
    return 0
}
