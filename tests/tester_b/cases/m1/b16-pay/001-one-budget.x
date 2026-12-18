// case: pay 可以只带一个预算
// stage: syntax
// expect: ok
fn f() {
    const answer = pay model.ask(prompt: q) within 8s
    return answer
}
