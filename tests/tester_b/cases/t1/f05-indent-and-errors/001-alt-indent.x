// case: 001-alt-indent
// stage: fmt
// expect: ok

  /// 整文件多缩进且每层 2 空格，仍应整理。
  fn two_space(x: I64) -> I64 {
    if x > 0 {
      return x
    }
    return 0
  }
