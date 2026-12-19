// case: 接收者没用到不报
// stage: names
// expect: ok
record Point {
    x: F64
}

fn (p: Point) show() {
    log("ok")
}
