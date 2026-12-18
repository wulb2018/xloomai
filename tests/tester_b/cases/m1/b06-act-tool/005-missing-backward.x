// case: act 漏写 backward
// stage: syntax
// expect: error X0020 @ 8
act bump() {
    forward {
        return 1
    }
}
