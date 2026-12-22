/// 一条结果。
pub record Hit {
    /// 标题。
    title: String
    /// 相关度。
    score: F64
}

/// 搜索失败的原因。
pub choice SearchErr {
    /// 索引还没建好。
    not_ready
    /// 查询写错了。
    bad_query(reason: String)
}

/// 搜索服务。
pub interface Search @1 remote {
    /// 查一段文字。
    fn query(text: String len 1..=200, limit: U8 in 1..=50) -> Result[List[Hit], SearchErr]
}

/// 提供搜索的线，部署在有索引的机器上。
strand Index @1 {
    /// 搜索服务。
    give search: Search@1
    var titles: List[String] = ["猫的习性", "怎样养猫", "狗的习性"]

    weave {
        provide search = self
    }

    fn query(text: String, limit: U8) -> Result[List[Hit], SearchErr] {
        if text.contains("*") {
            return err(SearchErr.bad_query(reason: "不支持通配符"))
        }
        var hits: List[Hit] = []
        for t in titles {
            if t.contains(text) and hits.len() < widen(limit) {
                hits.push(Hit { title: t, score: 1.0 })
            }
        }
        return ok(hits)
    }
}

/// 使用搜索的线。`Index` 在本机还是在另一台机器上，这里看不出来，也不用关心。
strand Ask @1 {
    need search: Search@1

    /// 查标题，每行一条。
    /// text: 要找的文字
    tool find(text: String len 1..=200) -> Result[String, SearchErr] {
        var out = ""
        for h in search.query(text: text, limit: 10)? {
            set out = "\{out}\{h.title}\n"
        }
        return ok(out)
    }
}
