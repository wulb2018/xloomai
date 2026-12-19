// case: 不在包里时，同目录另一个文件的声明看不见
// stage: names
// expect: error X0170 @ 5
fn caller() -> I64 {
    return helper()
}
