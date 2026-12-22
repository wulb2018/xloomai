// case: tf01-together-fire-valid
// stage: types
// expect: ok

/// 远端动作接口。
pub interface Api @1 {
    /// 可失败 fire。
    fn charge(id: String) -> Result[String, String] uses fire
    /// 带 pay 和 fire。
    fn billed(id: String) -> String uses pay, fire
    /// 补偿。
    fn refund(receipt: String) uses fire
    /// 普通函数。
    fn plain(n: I64) -> I64
}

/// 并发 fire 合法写法全覆盖（TF1 & TF3 正常路径）。
strand Runner @1 {
    need api: Api@1

    fn own_fire(tag: String) -> Result[String, String] uses fire {
        const r = fire api.charge(id: tag)
            compensate none
        return r
    }

    /// 两种 together、fire ?、fire pay within、自有 uses fire、混普通项、未解包 Result 不报 X0353。
    tool run(ids: List[String]) -> Result[List[String], String] uses fire, pay {
        const raw_list = together for id in ids limit 2 {
            fire api.charge(id: id)
                compensate none
        }
        const mixed = together {
            a: fire api.charge(id: "a")?
                compensate api.refund(receipt: it)
            b: fire pay api.billed(id: "b") within 1s
                compensate none
            c: fire own_fire(tag: "c")?
                compensate api.refund(receipt: it)
            d: api.plain(n: raw_list.len())
        }
        const b_len = match mixed.b {
            ok(s) => s.len()
            err(_) => 0
        }
        if b_len >= 0 and mixed.d >= 0 {
            return ok([mixed.a, mixed.c])
        }
        return ok([])
    }
}
