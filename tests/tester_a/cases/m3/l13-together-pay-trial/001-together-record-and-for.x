// case: together 记录形式与 together for 带上限，以及分支内 ? 传播错误
// stage: lower
// expect: ok
choice AskErr {
    timeout
}

/// 模型接口。
interface Model @1 {
    fn ask(prompt: String) -> Result[String, AskErr] uses pay
}

record Pair {
    a: String
    b: String
}

/// 并行扇出线。
strand Fanout @1 {
    need m1: Model@1
    need m2: Model@1

    /// 同时问两个模型。
    tool compare(q: String) -> Result[Pair, AskErr | OverBudget] uses pay {
        const r = together {
            first: (pay m1.ask(prompt: q) within 1000tok, 5s)?
            second: (pay m2.ask(prompt: q) within 1000tok, 5s)?
        }
        return ok(Pair { a: r.first, b: r.second })
    }

    /// 批量总结，带并发上限。
    tool batch(docs: List[String]) -> Result[List[String], AskErr | OverBudget] uses pay {
        const res = together for doc in docs limit 2 {
            (pay m1.ask(prompt: doc) within 500tok, 3s)?
        }
        return ok(res)
    }
}