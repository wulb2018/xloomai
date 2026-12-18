// case: expect 写在 test 块以及其中的 if、for、while 块里合法
// stage: syntax
// expect: ok
test "嵌套块中的 expect" {
    expect 1 + 1 == 2
    if true {
        expect 2 > 1
    }
    for i in 0..3 {
        expect i >= 0
    }
    var n = 0
    while n < 2 {
        expect n < 2
        set n = n + 1
    }
}