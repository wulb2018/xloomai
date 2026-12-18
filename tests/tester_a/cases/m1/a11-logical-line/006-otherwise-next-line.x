// case: otherwise 写在下一行报错 X0024
// stage: syntax
// expect: error X0024 @ 8
fn f(x: Bool) {
    trial {
        require x
    }
    otherwise {
        log("fallback")
    }
}