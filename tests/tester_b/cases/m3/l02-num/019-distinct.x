// case: 区分类型可以做同种运算
// stage: lower
// expect: ok
distinct UserId = U64

fn f() -> UserId {
    return UserId(1) + UserId(2)
}
