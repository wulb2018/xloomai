// case: during 写在循环里报 X0452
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
        for i in 0..2 {
            during a {
                a.ping()
                log("\{i}")
            }
        }
    }
}