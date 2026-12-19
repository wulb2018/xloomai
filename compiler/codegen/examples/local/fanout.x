// 给 spec/examples/fanout.x 的 Panel 提供离线服务。两个模型分别以大写和小写重述输入。
choice AskErr {
    timeout
    refused
}

record Layer {
    name: String
}

/// 本地回答服务。
interface Model @1 {
    fn ask(prompt: String) -> Result[String, AskErr] uses pay
}

/// 图层服务。
interface Canvas @1 {
    act add_layer(name: String) -> Layer commutes
}

/// 用大写重述请求。
strand Upper @1 {
    /// 第一路回答。
    give model_a: Model@1
    weave {
        provide model_a = self
    }
    fn ask(prompt: String) -> Result[String, AskErr] uses pay {
        return ok(prompt.trim().upper())
    }
}

/// 用小写重述请求。
strand Lower @1 {
    /// 第二路回答。
    give model_b: Model@1
    weave {
        provide model_b = self
    }
    fn ask(prompt: String) -> Result[String, AskErr] uses pay {
        return ok(prompt.trim().lower())
    }
}

/// 显示画布的图层变化。
strand Layers @1 {
    /// 本地画布。
    give canvas: Canvas@1
    weave {
        provide canvas = self
    }
    act add_layer(name: String) -> Layer commutes {
        forward {
            log("创建图层 \{name}")
            return Layer { name: name }
        }
        backward {
            log("撤回图层 \{name}")
        }
    }
}
