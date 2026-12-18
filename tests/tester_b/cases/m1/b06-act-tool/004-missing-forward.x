// case: act 漏写 forward
// stage: syntax
// expect: error X0020 @ 5
act bump() {
    backward {
        return 1
    }
}
