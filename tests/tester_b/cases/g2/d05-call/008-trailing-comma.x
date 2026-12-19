// case: 方法调用只有一个参数时末尾逗号可以不写名字
// stage: syntax
// expect: ok
fn f() {
    a.dist(b,)
}
