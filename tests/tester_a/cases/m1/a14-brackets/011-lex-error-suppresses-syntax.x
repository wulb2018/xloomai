// case: 有词法错误时不再报语法错误
// stage: syntax
// expect: error X0001 @ 5
fn f() {
    const a = $1
    const match = 2
}