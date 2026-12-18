// case: compensate 和 after 可以另起一行
// stage: syntax
// expect: ok
fn f() {
    fire mail.send(to: "a")
        compensate mail.recall(id: 1)
        after quiet
}
