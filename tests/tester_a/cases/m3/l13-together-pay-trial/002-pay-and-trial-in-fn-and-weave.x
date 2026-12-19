// case: trial 和 pay 分别在普通函数与织入体（step 函数）中降级
// stage: lower
// expect: ok
choice CallErr {
    failed
}

/// 远程接口。
interface Remote @1 {
    fn query(k: String) -> Result[I64, CallErr] uses pay
}

/// 渲染膜。
membrane TunerMem @1 {
    from shared "Local\\l13_tuner"
    field fps: F32 at 0x00 read
    field bias: F32 at 0x04 write
}

/// 试探与付费线。
strand TrialAndPay @1 {
    need remote: Remote@1
    need mem: TunerMem@1
    var best: I64 = 0

    weave {
        trial {
            mem.bias <~ 2.0
            wait 50ms
            require mem.fps >= 60.0
        } otherwise {
            log("reverted")
        }
    }

    fn probe(k: String) -> Result[I64, CallErr | OverBudget] uses pay {
        const v = (pay remote.query(k: k) within 200tok, 2s)?
        trial {
            require v > 0
            set best = v
        } otherwise {
            log("non-positive")
        }
        return ok(best)
    }
}