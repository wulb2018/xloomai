// case: 源码中出现全角标点报错 X0001
// stage: syntax
// expect: error X0001 @ 5
fn f() {
    const a = [1，2]
}