// case: 方法的接收者可以写成 var
// stage: syntax
// expect: ok
fn (var p: Point) shift(dx: F64, dy: F64) {
    set p.x = p.x + dx
}
