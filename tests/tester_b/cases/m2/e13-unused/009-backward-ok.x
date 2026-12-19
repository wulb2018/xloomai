// case: backward 的参数没用到不报
// stage: names
// expect: ok
act bump(by: I64) -> I64 {
    forward {
        return by
    }
    backward(x) {
        log("undo")
    }
}
