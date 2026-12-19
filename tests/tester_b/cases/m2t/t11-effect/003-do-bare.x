// case: 普通函数不能只写 do
// stage: types
// expect: error X0440 @ 9
fn note(text: String) {
    log(text)
}

fn go() {
    do note(text: "on")
}
