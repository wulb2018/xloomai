// case: 一根线不能有两个 weave
// stage: syntax
// expect: error X0408 @ 9
/// 一条线。
strand Demo @1 {
    weave {
        return 1
    }
    weave {
        return 2
    }
}
