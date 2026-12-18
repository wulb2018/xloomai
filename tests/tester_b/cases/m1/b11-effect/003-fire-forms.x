// case: fire 的 compensate 可以是 none、表达式，也可以再接 after quiet
// stage: syntax
// expect: ok
fn f() {
    fire mail.send(to: "a", body: "b") compensate none
    fire mail.send(to: "a", body: "b") compensate mail.recall(id: 1)
    fire mail.send(to: "a", body: "b") compensate none after quiet
}
