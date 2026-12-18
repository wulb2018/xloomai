// case: 合法的浮点数字面量（小数、科学计数法、大小写 E、正负指数）
// stage: syntax
// expect: ok
fn floats() {
    const a = 1.5
    const b = 0.0
    const c = 1_000.5_0
    const d = 1e3
    const e = 1E3
    const f = 1.5e-3
    const g = 2.0E+8
}