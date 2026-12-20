// case: 给 waiter 提供画面
// stage: lower
// expect: ok
/// 画面。
interface View @1 {
    /// 读。
    fn read() -> I64
}

/// 画面。
strand Screen @1 {
    /// 画面服务。
    give screen: View@1

    weave {
        provide screen = self
    }

    fn read() -> I64 {
        return 1
    }
}
