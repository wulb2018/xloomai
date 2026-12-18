// case: 没有 do 的 undo
// stage: syntax
// expect: error X0402 @ 5
fn f() {
    canvas.add_layer(name: "relight") undo canvas.remove(name: "relight")
}
