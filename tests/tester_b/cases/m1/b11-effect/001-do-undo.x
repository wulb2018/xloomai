// case: do 后面可以跟 undo
// stage: syntax
// expect: ok
fn f() {
    do canvas.add_layer(name: "relight") undo canvas.remove(name: "relight")
}
