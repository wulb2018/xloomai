use std.json

// 未修改的旧配置仍使用原先的后台任务收件人指纹。已保存的窗口配置随设置原件一起核对。
record PriorConnection {
    id: String
    url: String
    anthropic: Bool
    keyed: Bool
    effort: String
}

fn (link: Connection) owner_identity() -> String {
    if link.limits.is_some() {
        return json.encode(link)
    }
    return json.encode(PriorConnection {
        id: link.id,
        url: link.url,
        anthropic: link.anthropic,
        keyed: link.keyed,
        effort: link.effort,
    })
}

/// 对话窗口包括输入、预留的回答和独立思考预算。单位均为 token。
pub record Limits {
    context: I64
    output: I64
    thinking: I64
}

// 未确认的兼容端点不发送 thinking_budget。窗口是本地预算，不能扩大服务商上限。
fn model_limits(provider: String, model: String, saved: Option[Limits]) -> Result[Limits, String] {
    const flash = provider == "siliconflow" and model == "deepseek-ai/DeepSeek-V4.1-Flash"
    var defaults = Limits { context: 400000, output: 8192, thinking: 0 }
    if flash {
        set defaults.output = 16384
        set defaults.thinking = 4096
    }
    const limits = saved.unwrap_or(defaults)
    if limits.context < 1024 or limits.context > 10000000 {
        return err("上下文窗口应为 1,024 至 10,000,000 个 token。")
    }
    if limits.output < 1 or limits.output > 1048576 {
        return err("最大输出应为 1 至 1,048,576 个 token。")
    }
    if flash {
        if limits.context > 1048576 {
            return err("此模型的上下文上限为 1,048,576 个 token。")
        }
        if limits.thinking < 128 or limits.thinking > 32768 {
            return err("思考预算应为 128 至 32,768 个 token。")
        }
    } else if limits.thinking != 0 {
        return err("当前模型未启用独立思考预算。")
    }
    if limits.output + limits.thinking >= limits.context {
        return err("最大输出和思考预算之和必须小于上下文窗口。")
    }
    return ok(limits)
}

fn (limits: Limits) capacity() -> I64 {
    return limits.context - limits.output - limits.thinking
}

fn (limits: Limits) check_input(tokens: I64) -> Result[Unit, String] {
    if tokens > limits.capacity() {
        return err("本次输入约 \{tokens} 个 token，预留回答和思考后可用 \{limits.capacity()} 个。请缩短输入、减少附加内容或调整模型设置。")
    }
    return ok(())
}

// 多种模型共用近似值，计入序列化后的指令、工具表和图片。服务回报另行标明。
fn estimate_tokens(bytes: I64) -> I64 {
    return (bytes + 2) / 3
}

fn token_label(count: I64) -> String {
    if count >= 1000 and count % 1000 == 0 {
        return "\{count / 1000}K"
    }
    return "\{count}"
}

fn (limits: Limits) meter(tokens: I64, measured: Bool) -> String {
    var label = "预计输入"
    if measured {
        set label = "本轮用量"
    }
    return "\{label} \{token_label(tokens)} / \{token_label(limits.context)}"
}
