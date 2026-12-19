// case: 类型上的函数与选择的分支同名
// stage: names
// expect: error X0172 @ 9
choice Dir {
    north
    east
}

fn Dir.north() -> I64 {
    return 1
}
