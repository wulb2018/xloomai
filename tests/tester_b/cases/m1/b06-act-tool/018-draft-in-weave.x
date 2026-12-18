// case: draft 不能写在 weave 里
// stage: syntax
// expect: error X0403 @ 7
/// 一条线。
strand Demo @1 {
    weave {
        draft {
            return 1
        }
    }
}
