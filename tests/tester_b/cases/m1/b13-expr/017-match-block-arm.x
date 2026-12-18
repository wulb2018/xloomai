// case: match 的分支可以是块
// stage: syntax
// expect: ok
fn f() {
    match e {
        not_found(p) => {
            log(p)
        }
        other => log(other)
    }
}
