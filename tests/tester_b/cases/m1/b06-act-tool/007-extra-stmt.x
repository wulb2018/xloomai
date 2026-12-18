// case: act 里不能有 forward 和 backward 以外的语句
// stage: syntax
// expect: error X0020 @ 11
act bump() {
    forward {
        return 1
    }
    backward {
        return 2
    }
    const extra = 1
}
