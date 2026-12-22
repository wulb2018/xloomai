// case: 001-blanks-and-decls
// stage: fmt
// expect: ok

use std.math
const a = 1
const b = 2


const c = 3

/// 多行函数一。

fn f1() -> I64 {

    const x = 1


    return x

}
// 前置注释应在补空行之后
fn f2() -> I64 {
    return 2
}
strand S @1 {
    need p: A@1
    need q: B@1
    weave {
        log("hi")
    }
    // 成员前注释
    fn m1() -> I64 {
        return 1
    }
}
