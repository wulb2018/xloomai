// case: reweave 里可以 replace、retire 和 insert
// stage: syntax
// expect: ok
fn f() {
    reweave {
        replace counter with "counter_v3.xs"
        retire old_logger
        insert "metrics.xs"
    }
}
