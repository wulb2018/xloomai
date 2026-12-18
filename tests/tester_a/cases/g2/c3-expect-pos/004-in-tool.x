// case: 工具体里写 expect 报 X0027
// stage: syntax
// expect: error X0027 @ 8
/// 线文档。
strand S @1 {
    /// 工具文档。
    tool run() {
        expect true
    }
}