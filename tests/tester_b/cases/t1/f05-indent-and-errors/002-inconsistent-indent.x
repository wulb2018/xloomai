// case: 002-inconsistent-indent
// stage: fmt
// expect: error X0012 @ 7

fn bad_indent() -> I64 {
    const a = 1
      const b = 2
    return a + b
}
