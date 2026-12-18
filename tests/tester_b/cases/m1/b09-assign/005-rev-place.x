// case: 可撤销赋值的左边可以是字段和下标
// stage: syntax
// expect: ok
fn f() {
    a.b[0].c <~ 1
    items[0] <~ 1
    self.x <~ 1
}
