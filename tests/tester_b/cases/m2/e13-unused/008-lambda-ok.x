// case: lambda 参数没用到不报
// stage: names
// expect: ok
fn f() {
    const xs = [1, 2]
    const ys = xs.map(|p| 1)
    log("\{ys}")
}
