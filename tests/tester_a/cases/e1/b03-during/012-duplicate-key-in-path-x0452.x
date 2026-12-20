// case: 路径里同一个键出现两次报 X0452
// stage: types
// expect: error X0452 @ 13
/// 接口 A。
interface A @1 {
    fn ping()
}

/// 线。
strand S @1 {
    need a: A@1 optional
    during a {
        during a {
            a.ping()
        }
    }
}