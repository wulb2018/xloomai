// case: give 后面写了记录
// stage: names
// expect: error X0175 @ 11
record Config {
    name: String
}

/// 盒子。
strand Box @1 {
    /// 配置。
    give cfg: Config@1
}
