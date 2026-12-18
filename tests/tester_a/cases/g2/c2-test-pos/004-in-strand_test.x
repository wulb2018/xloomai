// case: 即使是 _test.x 文件，线里写 test 也报 X0026
// stage: syntax
// expect: error X0026 @ 6
/// 线文档。
strand S @1 {
    test "线里的测试" {
        expect true
    }
}