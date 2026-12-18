// case: 三处互不相关的语法错误都要报出来
// stage: syntax
// expect: error X0102 @ 7
// expect: error X0404 @ 11
// expect: error X0410 @ 15
fn a() {
    count = 1
}

fn b() {
    require ready
}

fn c() {
    fire go()
}
