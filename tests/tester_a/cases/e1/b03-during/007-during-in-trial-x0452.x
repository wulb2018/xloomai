// case: during 写在 trial 里报 X0452
// stage: types
// expect: error X0452 @ 14
/// 接口 A。
interface A @1 {
    fn ping()
}

/// 线。
strand S @1 {
    need a: A@1 optional
    weave {
        trial {
            during a {
                a.ping()
            }
        }
    }
}