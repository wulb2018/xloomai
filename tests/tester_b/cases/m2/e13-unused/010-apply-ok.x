// case: apply 的参数没用到不报
// stage: names
// expect: ok
/// 工人。
strand Worker @1 {
    /// 做一件事。
    tool work(note: String) {
        draft {
            log(note)
        }
        apply(x) {
            log("done")
        }
    }
}
