// case: 线里的 const 不能带 else
// stage: syntax
// expect: error X0020 @ 6
/// 一条线。
strand Demo @1 {
    const a = read() else {
        return 1
    }
}
