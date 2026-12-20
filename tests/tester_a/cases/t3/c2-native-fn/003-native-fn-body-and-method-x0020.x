// case: T3 C2 native fn 带函数体或写成方法报 X0020
// stage: syntax
// expect: error X0020 @ 7
// expect: error X0020 @ 10
// expect: error X0020 @ 12

native fn bad_body(x: I64) -> I64 {
    return x
}
native fn (p: I64) bad_method() -> I64

native x
