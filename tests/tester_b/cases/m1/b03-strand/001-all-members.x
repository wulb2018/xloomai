// case: 线可以包含全部成员种类
// stage: syntax
// expect: ok
/// 样例线。
strand Demo @1 {
    /// 对外的服务。
    give svc: Svc@1
    need dep: Dep@1
    need audit: Audit@1 optional
    keep state: State = State { value: 0 }
    var count: I64 = 0
    const limit: I64 = 10
    during audit {
        wait 1s
    }
    migrate state from OldState as old {
        return State { value: old.value }
    }
    weave {
        provide svc = self
    }
    fn current() -> I64 {
        return count
    }
    act bump(by: I64) -> I64 commutes {
        forward {
            set count = count + by
            return count
        }
        backward {
            set count = count - by
        }
    }
    /// 把计数写成给定值。
    tool reset(next: I64) {
        draft {
            return next
        }
        apply(result) {
            set count = result
        }
    }
}
