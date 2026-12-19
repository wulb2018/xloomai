// together：几件事同时进行（v0.2）。

/// 调用模型时可能出现的错误。
choice AskErr {
    timeout
    refused
}

/// 画布上的一个图层。
record Layer {
    name: String
}

/// 画布。
interface Canvas @1 {
    /// 加一个图层。
    act add_layer(name: String) -> Layer commutes
}

/// 比较两个模型的回答。
interface Comparer @1 {
    /// 同时问两个模型，返回两份回答。
    /// q: 问题
    fn compare(q: String) -> Result[Pair, AskErr | OverBudget] uses pay
}

/// 一个会回答问题的模型。
interface Model @1 {
    /// 回答一个问题。
    /// prompt: 问题
    fn ask(prompt: String) -> Result[String, AskErr] uses pay
}

/// 两份回答。
pub record Pair {
    a: String
    b: String
}

/// 同时请两个模型回答同一个问题，并比较它们的回答。
strand Panel @1 {
    need model_a: Model@1
    need model_b: Model@1
    need canvas: Canvas@1

    /// 比较两个模型的回答。
    give panel: Comparer@1

    var marks: List[Layer] = []

    weave {
        const layers = together {
            top: do canvas.add_layer(name: "panel-top")
            bottom: do canvas.add_layer(name: "panel-bottom")
        }
        set marks = [layers.top, layers.bottom]
        provide panel = self
    }

    /// 同时问两个模型，返回两份回答。两份回答都拿到才返回。
    /// q: 问题
    tool compare(q: String) -> Result[Pair, AskErr | OverBudget] uses pay {
        const r = together {
            a: pay model_a.ask(prompt: q) within 2000tok, 8s
            b: pay model_b.ask(prompt: q) within 2000tok, 8s
        }
        return ok(Pair { a: r.a?, b: r.b? })
    }

    /// 把每篇文档各总结一遍，最多同时进行 4 篇。结果的顺序和 docs 一致。
    /// docs: 要总结的文档
    tool summarize_all(docs: List[String]) -> List[Result[String, AskErr | OverBudget]] uses pay {
        return together for doc in docs limit 4 {
            pay model_a.ask(prompt: "用一句话总结：\{doc}") within 1000tok, 10s
        }
    }
}
