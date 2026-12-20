// case: test 块里写 hold 报 X0029
// stage: types
// expect: error X0029 @ 5
test "hold 不允许在 test 里" {
    hold {
        expect true
    }
}