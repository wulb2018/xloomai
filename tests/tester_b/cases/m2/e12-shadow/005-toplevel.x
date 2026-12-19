// case: 局部名字与本模块顶层名字同名
// stage: names
// expect: error X0173 @ 7
const limit = 10

fn f() -> I64 {
    const limit = 1
    return limit
}
