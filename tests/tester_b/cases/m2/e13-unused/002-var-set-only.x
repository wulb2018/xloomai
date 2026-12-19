// case: 局部 var 只被 set 赋值也算没用到
// stage: names
// expect: error X0174 @ 5
fn f() {
    var a = 1
    set a = 2
}
