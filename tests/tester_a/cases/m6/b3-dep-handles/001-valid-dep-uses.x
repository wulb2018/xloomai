// case: M6 B3 依赖句柄的合法用法
// stage: types
// expect: ok

/// 坐标记录。
record Pos {
    x: F32
    y: F32
}

/// 膜定义。
membrane Eng @1 {
    from shared "Local\\b3_ok"
    field pos: Pos at 0 read
    field mode: U8 at 8 write
}

/// 接口定义。
interface Svc @1 {
    fn ping() -> I64
    act mark(n: I64)
    fn notify(msg: String) uses fire
}

/// 依赖句柄的所有合法用法。
strand GoodUses @1 {
    need eng: Eng@1
    need svc: Svc@1
    need opt_eng: Eng@1 optional

    weave {
        const p = eng.pos
        const x = eng.pos.x
        const v = svc.ping()
        do svc.mark(n: v)
        eng.mode <~ 1
        const both = together {
            a: svc.ping()
            b: eng.pos.y
        }
        log("\{p.x},\{x},\{both.a},\{both.b}")
    }

    /// 触发 fire 的工具。
    tool send() uses fire {
        fire svc.notify(msg: "\{eng.pos.x}")
            compensate none
    }

    during opt_eng {
        log("\{opt_eng.pos.x}")
    }
}
