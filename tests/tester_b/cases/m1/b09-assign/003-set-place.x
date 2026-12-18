// case: set 的左边可以是字段和下标组成的位置
// stage: syntax
// expect: ok
fn f() {
    set a.b[0].c = 1
    set items[0] = 1
    set self.x = 1
}
