// case: const 值不能调用 var 接收者的方法
// stage: types
// expect: error X0711 @ 14
record Point {
    x: I64
}

fn (var p: Point) shift(by: I64) {
    set p.x = p.x + by
}

fn f() {
    const p = Point { x: 1 }
    p.shift(by: 1)
}
