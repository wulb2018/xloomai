// case: 本模块的类型能找到
// stage: names
// expect: ok
record Config {
    name: String
}

fn f(c: Config) -> Config {
    return c
}
