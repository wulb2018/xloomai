// case: reweave 里出现不认识的操作
// stage: syntax
// expect: error X0020 @ 6
fn f() {
    reweave {
        delete old_logger
    }
}
