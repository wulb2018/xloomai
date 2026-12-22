// case: ro1-errors-unhandled-and-bad-path
// stage: types
// expect: error X0353 @ 17
// expect: error X0320 @ 21

/// 接口。
pub interface W @1 {
    /// 运行。
    fn f() -> I64
}

/// 线。
strand M @1 {
    need w: W@1 optional
    /// 工具。
    tool t() -> I64 uses reweave {
        reweave {
            replace w with "a.xs"
        }
        const r = reweave {
            replace w with 123
        }
        return match r {
            ok(_) => 1
            err(_) => 0
        }
    }
}
