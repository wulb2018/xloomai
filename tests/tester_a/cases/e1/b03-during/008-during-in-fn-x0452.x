// case: during 写在线的 fn 里报 X0452
// stage: types
// expect: error X0452 @ 13
/// 接口 A。
interface A @1 {
    fn ping()
}

/// 线。
strand S @1 {
    need a: A@1 optional
    fn f() {
        during a {
            a.ping()
        }
    }
}