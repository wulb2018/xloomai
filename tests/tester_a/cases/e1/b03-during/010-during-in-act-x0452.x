// case: during 写在 act 里报 X0452
// stage: types
// expect: error X0452 @ 14
/// 接口 A。
interface A @1 {
    fn ping()
}

/// 线。
strand S @1 {
    need a: A@1 optional
    act op() {
        forward {
            during a {
                a.ping()
            }
        }
        backward {
        }
    }
}