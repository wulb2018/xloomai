// case: else 和 otherwise 与前一个块的 } 写在同一行
// stage: syntax
// expect: ok
fn branches(x: I64) {
    if x > 0 {
        log("pos")
    } else if x < 0 {
        log("neg")
    } else {
        log("zero")
    }
    trial {
        require x != 0
    } otherwise {
        log("fallback")
    }
}