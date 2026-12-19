// case: 记录字面量的类型是选择
// stage: names
// expect: error X0175 @ 10
choice Dir {
    north
    east
}

fn f() {
    const d = Dir { north: 1 }
    log("\{d}")
}
