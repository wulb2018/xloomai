// case: 同一种数字区分类型可以运算
// stage: types
// expect: ok
distinct UserId = U64

fn f() -> UserId {
    const a = UserId(1)
    const b = UserId(2)
    return a + b
}
