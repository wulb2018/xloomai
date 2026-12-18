// case: 织入体里写 expect 报 X0027
// stage: syntax
// expect: error X0027 @ 7
/// 线文档。
strand S @1 {
    weave {
        expect true
    }
}