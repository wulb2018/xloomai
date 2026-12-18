// case: trial 可以不带 otherwise
// stage: syntax
// expect: ok
fn f() {
    trial {
        require ready
    }
}
