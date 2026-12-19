// case: uses fire 的函数调用时要写 fire
// stage: types
// expect: error X0411 @ 9
fn shout(text: String) uses fire {
    log(text)
}

fn go() {
    shout(text: "hi")
}
