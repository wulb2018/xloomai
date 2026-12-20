// case: hold 不是表达式，报 X0020
// stage: syntax
// expect: error X0020 @ 7
/// 线。
strand S @1 {
    fn f() {
        const x = hold {
            log("a")
        }
    }
}