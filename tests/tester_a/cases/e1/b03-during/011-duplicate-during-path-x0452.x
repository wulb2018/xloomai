// case: 同一条路径写两个 during 报 X0452
// stage: types
// expect: error X0452 @ 15
/// 接口 A。
interface A @1 {
    fn ping()
}

/// 线。
strand S @1 {
    need a: A@1 optional
    during a {
        a.ping()
    }
    during a {
        a.ping()
    }
}