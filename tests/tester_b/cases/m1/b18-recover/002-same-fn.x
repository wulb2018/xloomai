// case: 同一函数里隔着一条正确语句的两处错误都要报出来
// stage: syntax
// expect: error X0102 @ 6
// expect: error X0404 @ 8
fn f() {
    count = 1
    const ok = 2
    require ready
}
