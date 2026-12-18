// case: 连续三段不完整的声明都要报错，而不是崩溃
// stage: syntax
// expect: error X0020 @ 6
// expect: error X0020 @ 7
// expect: error X0020 @ 8
strand Demo
interface Count
fn
