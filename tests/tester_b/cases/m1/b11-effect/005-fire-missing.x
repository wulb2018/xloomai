// case: fire 漏写 compensate
// stage: syntax
// expect: error X0410 @ 5
fn f() {
    fire mail.send(to: "a")
}
