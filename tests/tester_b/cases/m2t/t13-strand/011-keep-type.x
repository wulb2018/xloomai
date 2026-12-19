// case: keep 的初始值类型要相符
// stage: types
// expect: error X0320 @ 6
/// 盒子。
strand Box @1 {
    keep n: I64 = "no"

    weave {
    }
}
