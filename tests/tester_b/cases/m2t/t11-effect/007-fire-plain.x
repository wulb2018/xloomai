// case: 没有 uses fire 的函数不能写 fire
// stage: types
// expect: error X0411 @ 9
fn note(text: String) {
    log(text)
}

fn go() uses fire {
    fire note(text: "hi") compensate note(text: "bye")
}
