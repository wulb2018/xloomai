// case: 没有 uses pay 的函数不能写 pay
// stage: types
// expect: error X0421 @ 9
fn note() {
    log("x")
}

fn go() uses pay {
    const r = pay note() within 1tok
    match r {
        ok(_) => {}
        err(_) => {}
    }
}
