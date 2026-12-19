// case: 需要值的地方写了类型
// stage: names
// expect: error X0175 @ 9
record Config {
    name: String
}

fn f() {
    const a = Config
    log("\{a}")
}
