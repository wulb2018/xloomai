// case: 非公开的函数、记录、常量可以不写文档
// stage: syntax
// expect: ok
record Config {
    name: String
}

fn load() -> I64 {
    return 1
}

const limit = 10
