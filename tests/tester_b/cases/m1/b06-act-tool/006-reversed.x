// case: act 里 backward 写在 forward 前面
// stage: syntax
// expect: error X0020 @ 5
act bump() {
    backward {
        return 1
    }
    forward {
        return 2
    }
}
