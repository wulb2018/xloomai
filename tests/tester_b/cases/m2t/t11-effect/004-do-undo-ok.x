// case: 普通函数写成 do 加 undo
// stage: types
// expect: ok
fn note(text: String) {
    log(text)
}

fn go() {
    do note(text: "on") undo note(text: "off")
}
