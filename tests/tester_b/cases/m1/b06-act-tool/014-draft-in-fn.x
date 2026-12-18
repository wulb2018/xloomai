// case: draft 不能写在工具以外的函数里
// stage: syntax
// expect: error X0403 @ 5
fn f() {
    draft {
        return 1
    }
}
