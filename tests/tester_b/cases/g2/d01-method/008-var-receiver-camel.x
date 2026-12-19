// case: var 接收者的名字不是 snake_case
// stage: syntax
// expect: error X0103 @ 4
fn (var P: Point) shift() {}
