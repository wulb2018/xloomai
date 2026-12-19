// case: 类型.分支不存在
// stage: names
// expect: error X0170 @ 10
choice Dir {
    north
    east
}

fn f() {
    const d = Dir.south
    log("\{d}")
}
