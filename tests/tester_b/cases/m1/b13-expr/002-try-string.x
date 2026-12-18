// case: 问号后面可以带说明字符串，说明里可以有插值
// stage: syntax
// expect: ok
fn f(name: String) {
    const config = load_config(path) ? "启动时读取 \{name}"
    return config
}
