// case: together 的项不能修改外面的变量
// stage: types
// expect: error X0430 @ 15
record Point {
    x: I64
}

fn (var p: Point) bump(by: I64) {
    set p.x = p.x + by
}

fn f() {
    var p = Point { x: 1 }
    together {
        a: p.bump(by: 1)
    }
    log("\{p.x}")
}
