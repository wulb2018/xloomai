// case: trial 块里写 expect 报 X0027
// stage: syntax
// expect: error X0027 @ 6
fn f() {
    trial {
        expect true
    }
}