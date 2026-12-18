// case: trial 可以带 otherwise
// stage: syntax
// expect: ok
fn f() {
    trial {
        require ready
    } otherwise {
        return 1
    }
}
