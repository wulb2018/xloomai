// case: K1 C1 migrate 目标不存在/为 var 报 X0412；来源与现类型相同或重复来源报 X0413
// stage: types
// expect: error X0412 @ 13
// expect: error X0412 @ 16
// expect: error X0413 @ 19
// expect: error X0413 @ 25

/// 错误目标与重复来源测试线。
strand BadTarget @2 {
    var temp: I64 = 0
    keep count: I64 = 0

    migrate missing from I32 as old {
        return 0
    }
    migrate temp from I32 as old {
        return 0
    }
    migrate count from I64 as old {
        return old
    }
    migrate count from I32 as old {
        return widen(old)
    }
    migrate count from I32 as old {
        return widen(old) + 1
    }

    weave {
        log("\{temp},\{count}")
    }
}
