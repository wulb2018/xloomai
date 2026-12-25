use std.json
use std.net
use std.text

// 模型只能返回两个文件的内容。文件名、包清单、工具调用都由 IDE 决定。
record Code {
    source: String
    tests: String
}

record Message {
    role: String
    content: String
}

record Question {
    model: String
    messages: List[Message]
    max_tokens: I64
    stream: Bool
}

record Reasoning {
    effort: String
}

record DeepQuestion {
    model: String
    messages: List[Message]
    max_tokens: I64
    stream: Bool
    output_config: Reasoning
}

/// 用户保存的接口。宿主只给本次选择的目标发放权限。
pub record Connection {
    id: String
    url: String
    anthropic: Bool
    keyed: Bool
    effort: String
}

/// 可接收录音的预设服务及其时长上限。
pub record Listener {
    id: String
    models: List[String]
    seconds: I64
    chat: Bool
}

record Task {
    request: String
    current: Code
    diagnostics: String
}

/// 可选厂商。窗口和请求使用同一份地址，模型不能指定地址。
pub record Service {
    /// 凭据名。
    id: String
    /// 用户看到的名字。
    name: String
    /// 请求的完整地址。
    url: String
}

fn services() -> List[Service] {
    return [
        Service {
            id: "ollama",
            name: "Ollama · 本机",
            url: "http://127.0.0.1:11434/v1/chat/completions",
        },
        Service {
            id: "deepseek",
            name: "DeepSeek",
            url: "https://api.deepseek.com/chat/completions",
        },
        Service {
            id: "minimax",
            name: "MiniMax",
            url: "https://api.minimax.cn/v1/chat/completions",
        },
        Service { id: "openai", name: "OpenAI", url: "https://api.openai.com/v1/chat/completions" },
        Service { id: "anthropic", name: "Claude", url: "https://api.anthropic.com/v1/messages" },
        Service {
            id: "zhipu",
            name: "智谱",
            url: "https://open.bigmodel.cn/api/paas/v4/chat/completions",
        },
        Service { id: "kimi", name: "Kimi", url: "https://api.moonshot.cn/v1/chat/completions" },
        Service {
            id: "aliyun",
            name: "阿里云百炼",
            url: "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions",
        },
        Service {
            id: "volcano",
            name: "火山方舟",
            url: "https://ark.cn-beijing.volces.com/api/v3/chat/completions",
        },
        Service {
            id: "siliconflow",
            name: "硅基流动",
            url: "https://api.siliconflow.cn/v1/chat/completions",
        },
        Service {
            id: "openrouter",
            name: "OpenRouter",
            url: "https://openrouter.ai/api/v1/chat/completions",
        },
        Service {
            id: "groq",
            name: "Groq",
            url: "https://api.groq.com/openai/v1/chat/completions",
        },
    ]
}

/// 窗口选择的模型。磁盘上只保存模型名，不含凭据。
pub record Profiles {
    selected: String
    profiles: Map[String, List[String]]
}

/// 设置窗口和宿主都从这里取得允许的厂商，不需要授予任何权限。
strand Settings @1 {
    /// 选择厂商时只放行其中一个地址。
    tool providers() -> List[Service] {
        return services()
    }

    /// 语音与大模型独立选择，未选择时由系统本机听写。
    tool listeners() -> List[Listener] {
        return [
            Listener { id: "zhipu", models: ["glm-asr-2512"], seconds: 30, chat: false },
            Listener { id: "aliyun", models: ["qwen3-asr-flash"], seconds: 230, chat: true },
            Listener {
                id: "siliconflow",
                models: ["FunAudioLLM/SenseVoiceSmall", "TeleAI/TeleSpeechASR"],
                seconds: 300,
                chat: false,
            },
            Listener {
                id: "openai",
                models: ["gpt-4o-mini-transcribe", "gpt-4o-transcribe", "whisper-1"],
                seconds: 300,
                chat: false,
            },
            Listener {
                id: "groq",
                models: ["whisper-large-v3-turbo", "whisper-large-v3"],
                seconds: 300,
                chat: false,
            },
        ]
    }

    /// 保存设置前验证选择，把本次选中的模型排到该厂商的第一位。
    /// current: 上次保存的模型
    /// provider: 厂商名，空串为离线
    /// model: 模型名
    tool choose(current: Profiles, provider: String, model: String) -> Result[Profiles, String] {
        var saved = current.profiles
        if not provider.is_empty() {
            if not provider.starts_with("custom-") and not services().any(|s| s.id == provider) {
                return err("请选择列表中的厂商。")
            }
            const name = model.trim()
            if name.is_empty() or name.len() > 256 {
                return err("请填写有效的模型名。")
            }
            var models = [name]
            const previous = saved.get(provider).unwrap_or([])
            for item in previous {
                if item != name {
                    models.push(item)
                }
            }
            saved.insert(key: provider, value: models)
        }
        return ok(Profiles { selected: provider, profiles: saved })
    }
}

fn question(
    link: Connection,
    model: String,
    manual: String,
    task: Task,
) -> Result[net.Request, String] {
    const rules =
        \\你在 X IDE 里开发本地应用。下面是 X 手册。用户要求、已有源码和上次诊断在最后一条消息里。
        \\只返回 JSON 对象，键 source 和 tests，值分别为完整 main.x 和 main_test.x 的字符串，不要 Markdown。
        \\包名 work，只有一根 strand App @1，窗口调用 tool reply(input: String) -> String。用中文写 /// 说明，包括 input: 参数。用 keep 保存应用状态。
        \\不要写包清单、外部依赖、网络、文件或进程权限。保留已有功能和有效测试，新功能写能运行的测试。
    const request = Question {
        model: model,
        messages: [
            Message { role: "user", content: "\{rules}\n\{manual}\n\{rules}" },
            Message { role: "assistant", content: "请给我需求和已有代码。" },
            Message { role: "user", content: json.encode(task) },
        ],
        max_tokens: 8192,
        stream: false,
    }
    var body = json.encode(request)
    if link.anthropic and not link.effort.is_empty() {
        set body = json.encode(
            DeepQuestion {
                model: model,
                messages: request.messages,
                max_tokens: request.max_tokens,
                stream: false,
                output_config: Reasoning { effort: link.effort },
            },
        )
    }
    if link.url.is_empty() or model.trim().is_empty() {
        return err("还没选择模型。先输入 /帮助 查看离线操作和模型设置。")
    }
    return authorized(link: link, body: body)
}

fn authorized(link: Connection, body: String) -> Result[net.Request, String] {
    const req = net.Request.post(url: link.url, body: body, content_type: "application/json")
    if link.anthropic {
        const versioned = req.with_header(name: "anthropic-version", value: "2023-06-01")
        if link.keyed {
            return ok(versioned.with_key(header: "x-api-key", key: link.id))
        }
        return ok(versioned)
    }
    if link.keyed {
        return ok(req.with_bearer(link.id))
    }
    return ok(req)
}

fn answer(anthropic: Bool, response: net.Response) -> Result[Code, String] {
    if not response.is_ok() {
        return err("模型服务返回 HTTP \{response.status}，请检查模型名、额度和凭据。")
    }
    const value = json.parse(response.text()) else {
        return err("模型服务的回答不是 JSON。")
    }
    const path = match anthropic {
        true => "$.content[0].text"
        false => "$.choices[0].message.content"
    }
    const content = json.get[String](value: value, path: path) else {
        return err("没有收到模型的正文，请检查服务类型。")
    }
    const parts = content.trim().split("\u{60}\u{60}\u{60}")
    var raw = content
    if parts.len() == 3 and parts[0].is_empty() and parts[2].is_empty() {
        set raw = parts[1].trim()
        if raw.starts_with("json") {
            set raw = text.slice(s: raw, start: 4, end: raw.len()).trim()
        }
    }
    const code = json.decode_strict[Code](raw) else {
        return err("模型应返回只含 source、tests 的 JSON 对象。")
    }
    if code.source.trim().is_empty() or code.tests.trim().is_empty() {
        return err("模型必须同时给出程序和测试。")
    }
    return ok(code)
}
