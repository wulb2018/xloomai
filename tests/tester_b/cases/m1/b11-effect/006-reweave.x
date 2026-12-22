// case: reweave 里可以 retire 和 insert
// stage: syntax
// expect: ok
fn f() {
    reweave {
        retire old_logger
        insert "metrics.xs"
    }
}
