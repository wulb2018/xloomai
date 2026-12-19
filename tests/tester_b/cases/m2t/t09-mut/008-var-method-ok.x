// case: var 值可以调用 var 接收者的方法
// stage: types
// expect: ok
record Point {
    x: I64
}

fn (var p: Point) shift(by: I64) {
    set p.x = p.x + by
}

fn f() {
    var p = Point { x: 1 }
    p.shift(by: 1)
    log("\{p.x}")
}
