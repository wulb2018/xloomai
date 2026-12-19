// case: 给接口加方法
// stage: names
// expect: error X0175 @ 9
/// 画布。
interface Canvas @1 {
    fn len() -> U32
}

fn (c: Canvas) size() {
}
