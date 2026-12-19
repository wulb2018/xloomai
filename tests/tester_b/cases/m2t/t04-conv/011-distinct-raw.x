// case: 区分类型和底层类型不能混用
// stage: types
// expect: error X0320 @ 7
distinct UserId = U64

fn f() -> UserId {
    return 7
}
