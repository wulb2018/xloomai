// case: pay 可以带多个预算
// stage: syntax
// expect: ok
fn f() {
    const answer = pay model.ask(prompt: q) within 2000tok, 8s
    return answer
}
