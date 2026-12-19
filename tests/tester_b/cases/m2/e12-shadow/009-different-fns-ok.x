// case: 不同函数里的同名局部名字不算遮蔽
// stage: names
// expect: ok
fn f() {
    const n = 1
    log("\{n}")
}

fn g() {
    const n = 2
    log("\{n}")
}
