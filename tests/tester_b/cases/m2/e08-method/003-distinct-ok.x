// case: 本模块区分类型上的方法能解析
// stage: names
// expect: ok
distinct UserId = U64

fn (id: UserId) raw() -> U64 {
    log("\{id}")
    return 0
}
