// case: 外层在内层 during 之前提前 return 时内层不生效
// stage: lower
// expect: ok
/// 接口 A。
interface A @1 {
    fn ready() -> Bool
}

/// 接口 B。
interface B @1 {
    fn run()
}

/// 提前返回跳过内层 during。
strand S @1 {
    need a: A@1 optional
    need b: B@1 optional

    during a {
        if not a.ready() {
            return
        }
        during b {
            b.run()
        }
    }
}