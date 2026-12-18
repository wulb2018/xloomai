// case: 顶层 const 不能带 else
// stage: syntax
// expect: error X0020 @ 4
const a = read() else {
    return 1
}
