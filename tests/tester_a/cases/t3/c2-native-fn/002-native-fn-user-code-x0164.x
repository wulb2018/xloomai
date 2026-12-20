// case: T3 C2 用户代码写 native fn 报 X0164
// stage: types
// expect: error X0164 @ 6
// expect: error X0164 @ 9

native fn f(x: I64) -> I64

/// 公开原生函数也报 X0164。
pub native fn g(x: I64) -> I64
