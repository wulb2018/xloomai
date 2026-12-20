// case: 三层嵌套 during
// stage: lower
// expect: ok
/// 接口 A。
interface A @1 {
    fn fa() -> I64
}

/// 接口 B。
interface B @1 {
    fn fb(x: I64) -> I64
}

/// 接口 C。
interface C @1 {
    fn fc(x: I64)
}

/// 三层嵌套线。
strand S @1 {
    need a: A@1 optional
    need b: B@1 optional
    need c: C@1 optional

    during a {
        const x = a.fa()
        during b {
            const y = b.fb(x: x)
            during c {
                c.fc(x: x + y)
            }
        }
    }
}