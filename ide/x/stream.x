use std.json
use std.net
use std.text

// SSE 在每个增量中都可能重复模型、请求编号、用量等信息。传输量与合并后的回答分开限额。
const answer_limit: I64 = 8_388_608
const stream_limit: I64 = 33_554_432
const answer_too_large: String = "模型回答内容超过 8 MiB，未执行本轮工具。"
const bad_answer_encoding: String = "模型回答编码无效，未执行本轮工具。"

// EventReader 允许有损解码，模型工具参数则必须严格校验。只留跨网络块的字尾，
// 下一块会重新核对这几个字节，结束事件所在块也必须校验完整。
fn checked_tail(tail: Bytes, part: Bytes) -> Result[Bytes, String] {
    var data = part
    if not tail.is_empty() {
        set data = Bytes.join([tail, part])
    }
    if text.decode(data).is_some() {
        return ok("".bytes())
    }
    for n in 1..=3 {
        const at = data.len() - n
        const lead = data.get(at) else {
            break
        }
        if lead >= 194 and lead <= 244 and text.decode(data.slice(start: 0, end: at)).is_some() {
            return ok(data.slice(start: at, end: data.len()))
        }
    }
    return err(bad_answer_encoding)
}

// 仅在收到明确终态后生成完整消息。进度只显示已经收到的正文。
record Fragment {
    kind: String
    id: String
    name: String
    body: String
    signature: String
    initial: json.Value
}

record AnswerStream {
    pieces: List[Fragment]
    reply: String
    reasoning: List[String]
    retained: I64
    stop: String
    block_open: Bool
    started: Bool
    tokens: I64
    output: I64
}

fn empty_stream() -> AnswerStream {
    return AnswerStream {
        pieces: [],
        reply: "",
        reasoning: [],
        retained: 0,
        stop: "",
        block_open: false,
        started: false,
        tokens: 0,
        output: 0,
    }
}

fn (var incoming: AnswerStream) open_delta(message: json.Value) -> Result[Unit, String] {
    if json.get[json.Value](value: message, path: "$.error").is_ok() {
        return err("服务未完成本轮回答。")
    }
    const usage = json.get[I64](value: message, path: "$.usage.total_tokens")
    if usage.is_ok() {
        set incoming.tokens = usage.unwrap_or(0)
    }
    const choices = json.get[List[json.Value]](value: message, path: "$.choices").unwrap_or([])
    if choices.is_empty() and usage.is_ok() {
        return ok(())
    }
    if choices.len() != 1 or not incoming.stop.is_empty() {
        return err("流式回答缺少内容或顺序不符。")
    }
    const choice_part = choices[0]
    if number(v: choice_part, key: "index") != 0 {
        return err("流式回答缺少内容或顺序不符。")
    }
    const delta = object_of(v: choice_part, key: "delta")
    const content = field(v: delta, key: "content")
    const reasoning = field(v: delta, key: "reasoning_content")
    set incoming.retained = incoming.retained + content.len() + reasoning.len()
    if not content.is_empty() {
        set incoming.reply = "\{incoming.reply}\{content}"
    }
    if not reasoning.is_empty() {
        incoming.reasoning.push(reasoning)
    }
    const raw = object_of(v: delta, key: "tool_calls")
    var calls: List[json.Value] = []
    if raw != json.Value.null {
        const chunks = json.from_value[List[json.Value]](raw) else {
            return err("工具调用格式错误，未执行。")
        }
        set calls = chunks
    }
    for piece in calls {
        const id = field(v: piece, key: "id")
        const kind = field(v: piece, key: "type")
        if not kind.is_empty() and kind != "function" {
            return err("不支持这种工具调用。")
        }
        // 单个调用可省略序号，多路交错的参数不能靠到达顺序猜测。
        var at = json.get[I64](value: piece, path: "$.index").unwrap_or(-1)
        if object_of(
            v: piece,
            key: "index",
        ) == json.Value.null and calls.len() == 1 and incoming.pieces.len() <= 1 {
            set at = 0
        }
        if at < 0 or at > incoming.pieces.len() or at >= 24 {
            return err("工具调用序号无效。")
        }
        if at == incoming.pieces.len() {
            incoming.pieces.push(Fragment {
                kind: "function",
                id: "",
                name: "",
                body: "",
                signature: "",
                initial: json.Value.null,
            })
        }
        var slot = incoming.pieces[at]
        const name = field(v: piece, key: "function.name")
        if not id.is_empty() {
            if not slot.id.is_empty() and id != slot.id {
                return err("同一工具调用的编号发生变化。")
            }
            if slot.id.is_empty() {
                set incoming.retained = incoming.retained + id.len()
                set slot.id = id
            }
        }
        if not name.is_empty() {
            if not slot.name.is_empty() and name != slot.name {
                return err("同一工具调用的名称发生变化。")
            }
            if slot.name.is_empty() {
                set incoming.retained = incoming.retained + name.len()
                set slot.name = name
            }
        }
        const argument = object_of(v: piece, key: "function.arguments")
        if argument != json.Value.null and not json.from_value[String](argument).is_ok() {
            return err("工具参数片段格式错误，未执行。")
        }
        const args = field(v: piece, key: "function.arguments")
        set incoming.retained = incoming.retained + args.len()
        set slot.body = "\{slot.body}\{args}"
        set incoming.pieces[at] = slot
    }
    set incoming.stop = field(v: choice_part, key: "finish_reason")
    return ok(())
}

fn (var incoming: AnswerStream) messages_delta(message: json.Value) -> Result[Bool, String] {
    const kind = field(v: message, key: "type")
    if kind == "ping" {
        return ok(false)
    }
    if kind == "message_start" and not incoming.started {
        set incoming.started = true
        const usage = object_of(v: message, key: "message.usage")
        set incoming.tokens = number(v: usage, key: "input_tokens") + number(
            v: usage,
            key: "cache_read_input_tokens",
        ) + number(
            v: usage,
            key: "cache_creation_input_tokens",
        )
        return ok(false)
    }
    if not incoming.started {
        return err("模型未开始回答。")
    }
    if kind == "message_stop" and not incoming.block_open {
        return ok(true)
    }
    if kind == "message_delta" and not incoming.block_open and incoming.stop.is_empty() {
        set incoming.output = number(v: message, key: "usage.output_tokens")
        set incoming.stop = field(v: message, key: "delta.stop_reason")
        return ok(false)
    }
    if not incoming.stop.is_empty() {
        return err("模型返回了多余的内容块。")
    }
    const at = json.get[I64](value: message, path: "$.index").unwrap_or(-1)
    if kind == "content_block_start" and not incoming.block_open and at == incoming.pieces.len() and at < 128 {
        const initial = object_of(v: message, key: "content_block")
        set incoming.retained = incoming.retained + json.encode(initial).len()
        const tag = field(v: initial, key: "type")
        var body = ""
        if tag == "text" {
            set body = field(v: initial, key: "text")
            set incoming.reply = "\{incoming.reply}\{body}"
        } else if tag == "thinking" {
            set body = field(v: initial, key: "thinking")
        } else if tag != "tool_use" and tag != "redacted_thinking" {
            return err("不支持这种模型内容块。")
        }
        incoming.pieces.push(Fragment {
            kind: tag,
            id: field(v: initial, key: "id"),
            name: field(v: initial, key: "name"),
            body: body,
            signature: field(v: initial, key: "signature"),
            initial: initial,
        })
        set incoming.block_open = true
        return ok(false)
    }
    if not incoming.block_open or at != incoming.pieces.len() - 1 {
        return err("模型内容块顺序不符。")
    }
    if kind == "content_block_stop" {
        set incoming.block_open = false
        return ok(false)
    }
    if kind != "content_block_delta" {
        return err("模型未完成本轮回答。")
    }
    var part = incoming.pieces[at]
    const before = part.body.len() + part.signature.len()
    const delta = object_of(v: message, key: "delta")
    const tag = field(v: delta, key: "type")
    if tag == "text_delta" and part.kind == "text" {
        const value = field(v: delta, key: "text")
        set part.body = "\{part.body}\{value}"
        set incoming.reply = "\{incoming.reply}\{value}"
    } else if tag == "input_json_delta" and part.kind == "tool_use" {
        const value = json.get[String](value: delta, path: "$.partial_json") else {
            return err("工具参数片段格式错误，未执行。")
        }
        const initial = object_of(v: part.initial, key: "input")
        if initial != json.Value.null and initial != as_json("{}") {
            return err("工具参数与起始内容冲突，未执行。")
        }
        set part.initial = json.Value.null
        set part.body = "\{part.body}\{value}"
    } else if tag == "thinking_delta" and part.kind == "thinking" {
        const value = field(v: delta, key: "thinking")
        set part.body = "\{part.body}\{value}"
    } else if tag == "signature_delta" and part.kind == "thinking" {
        const value = field(v: delta, key: "signature")
        set part.signature = "\{part.signature}\{value}"
    } else {
        return err("模型内容块类型不符。")
    }
    set incoming.retained = incoming.retained + part.body.len() + part.signature.len() - before
    set incoming.pieces[at] = part
    return ok(false)
}

fn (var incoming: AnswerStream) accept(event: net.Event, anthropic: Bool) -> Result[Bool, String] {
    if event.data.len() > answer_limit {
        return err("单条模型事件超过 8 MiB，未执行本轮工具。")
    }
    const data = event.data.trim()
    if event.name == "error" {
        return err("模型服务中途报错，未执行本轮工具。")
    }
    if data.is_empty() {
        return ok(false)
    }
    if not anthropic and data == "[DONE]" {
        return ok(true)
    }
    const value = json.parse(data) else {
        return err("模型事件不是完整的 JSON。")
    }
    var done = false
    if anthropic {
        set done = incoming.messages_delta(value)?
    } else {
        incoming.open_delta(value)?
    }
    if incoming.retained > answer_limit {
        return err(answer_too_large)
    }
    return ok(done)
}

// 一个完整的参数对象才可以进入行动队列。只有模型消息带回推理字段和签名。
fn (incoming: AnswerStream) finish(anthropic: Bool) -> Result[net.Response, String] {
    var ids: List[String] = []
    var contents: List[json.Value] = []
    for block in incoming.pieces {
        if block.kind == "redacted_thinking" {
            contents.push(block.initial)
            continue
        }
        if block.kind == "text" {
            contents.push(as_json("{\"type\":\"text\",\"text\":\{json.encode(block.body)}}"))
            continue
        }
        if block.kind == "thinking" {
            contents.push(
                as_json(
                    "{\"type\":\"thinking\",\"thinking\":\{json.encode(block.body)},\"signature\":\{json.encode(block.signature)}}",
                ),
            )
            continue
        }
        if block.id.is_empty() or block.name.is_empty() or ids.contains(
            block.id,
        ) or ids.len() >= 24 {
            return err("模型工具调用编号或名称无效，未执行。")
        }
        ids.push(block.id)
        var args = block.body
        if anthropic and args.is_empty() and block.initial != json.Value.null {
            const initial = object_of(v: block.initial, key: "input")
            set args = json.encode(initial)
        }
        if not json.decode[Map[String, json.Value]](args).is_ok() {
            return err("模型工具参数不完整，未执行。")
        }
        const id = json.encode(block.id)
        const name = json.encode(block.name)
        if anthropic {
            contents.push(
                as_json("{\"type\":\"tool_use\",\"id\":\{id},\"name\":\{name},\"input\":\{args}}"),
            )
        } else {
            contents.push(
                as_json(
                    "{\"type\":\"function\",\"id\":\{id},\"function\":{\"name\":\{name},\"arguments\":\{json.encode(args)}}}",
                ),
            )
        }
    }
    const text_only = ids.is_empty()
    if anthropic {
        if (
            text_only
            and not ["end_turn", "stop_sequence"].contains(incoming.stop)
        ) or (not text_only and incoming.stop != "tool_use") {
            return err("模型回答未正常结束，未执行本轮工具。")
        }
        return ok(
            net.Response.of_json(
                "{\"content\":\{json.encode(contents)},\"usage\":{\"input_tokens\":\{incoming.tokens},\"output_tokens\":\{incoming.output}}}",
            ),
        )
    }
    if (text_only and incoming.stop != "stop") or (
        not text_only
        and incoming.stop != "tool_calls"
    ) {
        return err("模型回答未正常结束，未执行本轮工具。")
    }
    var extra = ""
    if not incoming.reasoning.is_empty() {
        const thought = text.join(parts: incoming.reasoning, sep: "")
        set extra = ",\"reasoning_content\":\{json.encode(thought)}"
    }
    if not text_only {
        set extra = "\{extra},\"tool_calls\":\{json.encode(contents)}"
    }
    const wire = "{\"role\":\"assistant\",\"content\":\{json.encode(incoming.reply)}\{extra}}"
    return ok(
        net.Response.of_json(
            "{\"choices\":[{\"message\":\{wire}}],\"usage\":{\"total_tokens\":\{incoming.tokens}}}",
        ),
    )
}
