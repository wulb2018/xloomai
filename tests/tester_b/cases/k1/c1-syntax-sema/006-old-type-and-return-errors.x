// case: K1 C1 migrate 内 old 字段不存在报 X0330、返回类型不对报 X0320、缺 return 报 X0340
// stage: types
// expect: error X0330 @ 18
// expect: error X0320 @ 20
// expect: error X0340 @ 23

/// 旧记录。
record Old {
    a: I32
}

/// old 类型与返回检查。
strand OldTypeErr @2 {
    keep k1: I64 = 0
    keep k2: I64 = 0

    migrate k1 from Old as old {
        const bad = old.missing
        log("\{bad}")
        return "not_i64"
    }

    migrate k2 from I32 as old {
        if old > 0 {
            return widen(old)
        }
    }

    weave {
        log("\{k1},\{k2}")
    }
}
