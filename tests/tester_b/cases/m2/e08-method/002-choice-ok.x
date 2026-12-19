// case: 本模块选择上的方法能解析
// stage: names
// expect: ok
choice Dir {
    north
    east
}

fn (d: Dir) turn() -> Dir {
    log("\{d}")
    return Dir.east
}
