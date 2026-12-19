// case: 区分类型包一层再取出
// stage: types
// expect: ok
distinct UserId = U64

fn f() -> U64 {
    const id = UserId(7)
    return id.value
}
