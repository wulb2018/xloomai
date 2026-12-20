// case: 内层 during 读取外层在它之前定义的 const 和 var
// stage: lower
// expect: ok
/// 接口 A。
interface A @1 {
    fn get() -> I64
}

/// 接口 B。
interface B @1 {
    fn send(x: I64)
}

/// 嵌套 during 读外层变量。
strand S @1 {
    need a: A@1 optional
    need b: B@1 optional

    during a {
        const c = a.get()
        var v = c + 1
        set v = v + 2
        during b {
            b.send(x: c + v)
        }
    }
}