// case: 浮点数配全部七个合法单位
// stage: syntax
// expect: ok
fn qty_float() {
    const a = 1.5ns
    const b = 2.5us
    const c = 3.5ms
    const d = 1.5s
    const e = 0.5min
    const f = 2.25h
    const g = 1e3tok
}