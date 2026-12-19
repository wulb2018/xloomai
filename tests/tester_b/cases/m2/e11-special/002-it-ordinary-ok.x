// case: it 不是关键字，可以当普通名字
// stage: names
// expect: ok
fn f() -> I64 {
    const it = 1
    return it
}
