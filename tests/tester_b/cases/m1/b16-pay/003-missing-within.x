// case: pay 漏写 within
// stage: syntax
// expect: error X0420 @ 5
fn f() {
    const answer = pay model.ask(prompt: q)
    return answer
}
