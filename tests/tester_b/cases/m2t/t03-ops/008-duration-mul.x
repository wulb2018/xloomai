// case: 两个 Duration 不能相乘
// stage: types
// expect: error X0322 @ 5
fn f() -> Duration {
    return 1s * 2s
}
