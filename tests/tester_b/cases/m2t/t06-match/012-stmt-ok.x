// case: match 当语句时不检查分支的值类型
// stage: types
// expect: ok
fn f(b: Bool) {
    match b {
        true => 1
        false => "no"
    }
}
