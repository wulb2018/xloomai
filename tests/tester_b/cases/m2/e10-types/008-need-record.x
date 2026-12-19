// case: need 后面写了记录
// stage: names
// expect: error X0175 @ 10
record Config {
    name: String
}

/// 盒子。
strand Box @1 {
    need cfg: Config@1
}
