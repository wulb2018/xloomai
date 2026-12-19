// case: together 可以写在工具体里
// stage: syntax
// expect: ok
/// 一条线。
strand Panel @1 {
    /// 同时做两件事。
    tool run() {
        const r = together {
            left: 1
            right: 2
        }
    }
}
