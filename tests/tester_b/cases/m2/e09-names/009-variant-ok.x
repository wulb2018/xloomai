// case: 类型.分支能找到
// stage: names
// expect: ok
choice Dir {
    north
    east
}

fn f() -> Dir {
    return Dir.east
}
