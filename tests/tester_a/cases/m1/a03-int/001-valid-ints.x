// case: 合法的十进制、下划线分隔、十六进制、二进制整数
// stage: syntax
// expect: ok
fn ints() {
    const a = 0
    const b = 42
    const c = 1_000_000
    const d = 0x0
    const e = 0xff
    const f = 0xFF_AA
    const g = 0b0
    const h = 0b1010_0101
}