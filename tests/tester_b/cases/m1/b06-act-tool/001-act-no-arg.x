// case: forward 没有返回值时 backward 不带参数
// stage: syntax
// expect: ok
act bump() {
    forward {
        return 1
    }
    backward {
        return 1
    }
}
