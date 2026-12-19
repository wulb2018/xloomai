// case: var 接收者的方法修改调用方的值
// stage: lower
// expect: ok
record Point {
    x: I64
}

fn (var p: Point) bump() {
    set p.x = p.x + 1
}

fn f() -> I64 {
    var p = Point { x: 1 }
    p.bump()
    return p.x
}
