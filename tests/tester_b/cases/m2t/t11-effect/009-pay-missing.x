// case: uses pay 的函数调用时要写 pay
// stage: types
// expect: error X0421 @ 9
fn cost() uses pay {
    log("x")
}

fn go() {
    cost()
}
