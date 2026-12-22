// case: tf02-together-fire-syntax-errors
// stage: syntax
// expect: error X0410 @ 15
// expect: error X0031 @ 18
// expect: error X0020 @ 22
// expect: error X0020 @ 23
// expect: error X0020 @ 24
// expect: error X0020 @ 29

/// 语法错误测试线。
strand Bad @1 {
    /// 漏 compensate、after quiet、括号/列表/参数内 fire。
    tool t() -> I64 uses fire {
        const r1 = together {
            a: fire f()
        }
        const r2 = together {
            a: fire f()
                compensate none
                after quiet
        }
        const p = (fire f() compensate none)
        const xs = [fire f() compensate none]
        const s = g(x: fire f() compensate none)
        return r1.a + r2.a + p + xs.len() + s
    }

    /// 线成员不能写 pub。
    pub fn bad_pub() -> I64 {
        return 1
    }
}
