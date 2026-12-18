// case: backward 可以接收 forward 的返回值
// stage: syntax
// expect: ok
act bump(by: I64) -> I64 commutes {
    forward {
        return by
    }
    backward(result) {
        return result
    }
}
