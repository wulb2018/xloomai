// case: 字符串插值支持调用、字段、运算、记录字面量
// stage: syntax
// expect: ok
record Point {
    x: I64
    y: I64
}

fn interp(a: I64, b: I64, p: Point) -> String {
    const s1 = "call=\{foo(a)}, field=\{p.x}, math=\{a + b}"
    const s2 = "rec=\{Point { x: 1, y: 2 }}"
    return s1
}
