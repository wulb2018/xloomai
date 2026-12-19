// case: 函数里按名字同时收集多项
// stage: syntax
// expect: ok
fn f() {
    const r = together {
        left: 1
        right: 2
    }
}
