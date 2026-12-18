// case: 选择分支必须是 snake_case
// stage: syntax
// expect: error X0103 @ 5
choice Good {
    NotFound(path: String)
}
