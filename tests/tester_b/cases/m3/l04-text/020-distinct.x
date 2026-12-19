// case: 插值按底层类型写出区分类型
// stage: lower
// expect: ok
distinct UserId = U64

fn f() {
    const id = UserId(7)
    log("\{id}")
}
