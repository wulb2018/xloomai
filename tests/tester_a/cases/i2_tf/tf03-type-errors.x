// case: tf03-together-fire-type-errors
// stage: types
// expect: error X0441 @ 23
// expect: error X0411 @ 32
// expect: error X0442 @ 42
// expect: error X0442 @ 54

/// 接口。
pub interface Api @1 {
    /// fire 动作。
    fn send() -> I64 uses fire
    /// 普通函数。
    fn plain() -> I64
}

/// 类型错误：缺 uses fire、fire 普通函数、在 weave/draft 中写 fire。
strand BadTypes @1 {
    need api: Api@1

    /// 缺 uses fire 报 X0441。
    tool no_uses() -> I64 {
        const r = together {
            a: fire api.send()
                compensate none
        }
        return r.a
    }

    /// fire 普通函数报 X0411。
    tool fire_plain() -> I64 uses fire {
        const r = together {
            a: fire api.plain()
                compensate none
        }
        return r.a
    }

    /// draft 里禁止 fire 报 X0442。
    tool in_draft() -> Preview[I64] uses fire {
        draft {
            const r = together {
                a: fire api.send()
                    compensate none
            }
            return r.a
        }
        apply(x) {
            log("\{x}")
        }
    }

    weave {
        const r = together {
            a: fire api.send()
                compensate none
        }
        log("\{r.a}")
    }
}
