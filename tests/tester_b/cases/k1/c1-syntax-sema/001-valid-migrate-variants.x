// case: K1 C1 合法 migrate 写法（多来源、泛型、选择、内置类型 widen、fail、未用 old、线常量与模块函数）
// stage: types
// expect: ok

/// 泛型旧记录。
record OldBox[T] {
    v: T
}

/// 旧选择。
choice OldMode {
    off
    on(level: I32)
}

/// 辅助模块函数。
fn helper(n: I64) -> I64 {
    return n + 1
}

/// 泛型模块函数。
fn id[T](x: T) -> T {
    return x
}

/// 合法 migrate 线。
strand ValidMig @2 {
    const base: I64 = 10
    keep count: I64 = 0
    keep label: String = ""

    migrate count from I32 as old {
        if old < 0 {
            fail("neg")
        }
        return helper(widen(old)) + base
    }

    migrate count from OldBox[I32] as old {
        return id(widen(old.v))
    }

    migrate count from OldMode as old {
        return match old {
            OldMode.off => 0
            OldMode.on(level) => widen(level)
        }
    }

    migrate label from I32 as old {
        return "fixed"
    }

    weave {
        log("\{count},\{label}")
    }
}
