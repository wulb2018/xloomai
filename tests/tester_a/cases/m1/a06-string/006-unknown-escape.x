// case: 字符串中不认识的转义 \q 报错 X0003
// stage: syntax
// expect: error X0003 @ 5
fn f() {
    const s = "a\qb"
}