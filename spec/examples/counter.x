// keep / migrate、act 与 commutes。

/// 第 1 版的计数器状态：只有计数。只用来在换线时迁移（types.md 9.5）。
record CounterStateV1 {
    value: I64
}

/// 计数器的状态。
pub record CounterState @2 {
    value: I64
    hits: I64
}

/// 计数器对外提供的接口。
interface Count @1 {
    /// 当前计数。
    fn value() -> I64
    /// 增加计数。和其他线的增加可以任意交换顺序。
    /// by: 增加多少
    act bump(by: I64) -> I64 commutes
}

/// 计数器。
strand Counter @2 {
    /// 计数服务。
    give count: Count@1

    keep state: CounterState @2 = CounterState { value: 0, hits: 0 }

    migrate state from CounterStateV1 as old {
        return CounterState {
            value: old.value,
            hits: 0,
        }
    }

    weave {
        provide count = self
    }

    fn value() -> I64 {
        return state.value
    }

    act bump(by: I64) -> I64 commutes {
        forward {
            set state.value = state.value + by
            set state.hits = state.hits + 1
            return state.value
        }
        backward {
            set state.value = state.value - by
        }
    }
}
