// case: during 直接写在织入体里并读取织入体的局部变量
// stage: lower
// expect: ok
/// 接口 A。
interface A @1 {
    fn send(x: I64)
}

/// 织入体内的 during。
strand S @1 {
    need a: A@1 optional

    weave {
        const base = 10
        var n = base + 5
        set n = n + 1
        during a {
            a.send(x: base + n)
        }
    }
}