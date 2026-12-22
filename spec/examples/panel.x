// 同时问几个模型：`together` 的一项可以是 fire（grammar.md 6.7）。

/// 问模型失败的原因。
pub choice AskError {
    refused(reason: String)
}

/// 一个模型。每问一次都要花钱，问了就收不回来。
pub interface Model @1 {
    /// 问一句。
    fn ask(prompt: String) -> Result[String, AskError] uses fire
    /// 告诉模型这个回答不要了。
    fn discard(answer: String) uses fire
}

/// 两个角度的看法。
pub record Views {
    pro: String
    con: String
}

/// 评审小组。
strand Panel @1 {
    need model: Model@1

    /// 同时问几个问题，最多三个一起。每个问题各自成功或失败。
    /// questions: 要问的问题
    tool ask_all(questions: List[String]) -> List[Result[String, AskError]] uses fire {
        return together for q in questions limit 3 {
            fire model.ask(prompt: q)
                compensate none
        }
    }

    /// 同时问正反两面。有一面失败，另一面的回答也不要了。
    /// topic: 话题
    tool both_sides(topic: String) -> Result[Views, AskError] uses fire {
        const r = together {
            pro: fire model.ask(prompt: "说说赞成\{topic}的理由")?
                compensate model.discard(answer: it)
            con: fire model.ask(prompt: "说说反对\{topic}的理由")?
                compensate model.discard(answer: it)
        }
        return ok(Views { pro: r.pro, con: r.con })
    }
}
