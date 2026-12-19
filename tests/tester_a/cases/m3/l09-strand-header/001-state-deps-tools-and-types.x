// case: 线的状态区、必需与可选依赖、膜依赖、提供接口、普通与草稿工具、间接类型表
// stage: lower
// expect: ok
record Inner {
    v: U16
}

record Outer {
    inner: Inner
    count: I64
}

/// 计数接口。
interface Counter @1 {
    fn get() -> I64
    act add(n: I64) -> I64 commutes
    act unused_act() -> Unit
}

/// 审计接口。
interface Audit @1 {
    fn note(msg: String)
}

/// 输出接口。
interface Reporter @1 {
    fn summary() -> Outer
}

/// 渲染膜。
membrane Engine @1 {
    from shared "Local\\l09_engine"
    field fps: F32 at 0x00 read
    field mode: U8 at 0x04 write
    field unused_w: U8 at 0x08 write
}

/// 综合线。
strand FullStrand @1 {
    need counter: Counter@1
    need audit: Audit@1 optional
    need eng: Engine@1
    /// 输出接口。
    give rep: Reporter@1

    keep saved: U8 = 3
    var total: I64 = 10

    weave {
        const prev = do counter.add(n: 1)
        set total = total + prev
        eng.mode <~ saved
        provide rep = self
    }

    during audit {
        audit.note(msg: "ready")
    }

    fn summary() -> Outer {
        return Outer { inner: Inner { v: 1 }, count: total }
    }

    /// 读取当前计数。
    tool read_total() -> I64 {
        return total + counter.get()
    }

    /// 草稿工具。
    tool bump_preview(by: I64) -> Preview[I64] {
        draft {
            return total + by
        }
        apply(next_val) {
            set total = next_val
        }
    }
}