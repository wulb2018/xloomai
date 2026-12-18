// case: 方括号可以写在名字后面再紧跟调用
// stage: syntax
// expect: ok
fn f(x: I64) {
    const back = narrow[U8](x)?
    return back
}
