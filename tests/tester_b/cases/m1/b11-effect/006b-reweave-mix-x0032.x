// case: reweave 里 replace 和 retire/insert 不能混写
// stage: syntax
// expect: error X0032 @ 7
fn f() {
    reweave {
        replace counter with "counter_v3.xs"
        retire old_logger
        insert "metrics.xs"
    }
}
