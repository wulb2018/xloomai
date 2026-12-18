// case: 1..10 和 1..=10 应解析为范围而不是浮点数
// stage: syntax
// expect: ok
fn ranges() {
    for i in 1..10 {
        log("\{i}")
    }
    for j in 1..=10 {
        log("\{j}")
    }
}