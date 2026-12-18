// case: 文档注释 /// 参与缩进检查，缩进不对报错 X0012
// stage: syntax
// expect: error X0012 @ 6
/// 线文档。
strand S @1 {
  /// 成员文档缩进错了。
    fn f() {
    }
}