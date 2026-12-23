//! Anthropic 的 Messages API，用官方的 Rust SDK。

use base64::prelude::{Engine, BASE64_STANDARD};
use anthropic::{
    types::{beta::messages::*, messages::Model, models::ModelListParams},
    ApiErrorKind, CallError, Client, StreamError,
};
use serde_json::Value;
use x_keys::Secret;

use super::{cause, picture_kind, Call, Delta, Failure, Input, Reply, Stop, Tool};
use crate::settings::Service;

pub struct Chat {
    client: Client,
    params: MessageCreateParams,
}

const OFFICIAL: &str = "https://api.anthropic.com";

fn client(service: &Service, secret: Option<Secret>) -> Result<Client, Failure> {
    let key = secret.as_ref().map_or("none", |s| s.expose());
    anthropic::ClientBuilder::new()
        .api_key(key)
        .base_url(&service.url)
        .build()
        .map_err(|e| Failure::new(format!("大模型的设置有误：{e}")))
}

pub async fn list(service: &Service, secret: Option<Secret>) -> Result<Vec<String>, Failure> {
    let params = ModelListParams::new().limit(1000);
    let page = client(service, secret)?.models().list(params).await.map_err(call_failed)?;
    Ok(page.data.into_iter().map(|m| m.id).collect())
}

impl Chat {
    pub fn new(
        service: &Service,
        secret: Option<Secret>,
        system: &str,
        tools: &[Tool],
    ) -> Result<Self, Failure> {
        let client = client(service, secret)?;
        let effort = match service.effort.as_deref() {
            Some("low") => BetaEffortLevel::Low,
            Some("high") => BetaEffortLevel::High,
            Some("xhigh") => BetaEffortLevel::XHigh,
            Some("max") => BetaEffortLevel::Max,
            _ => BetaEffortLevel::Medium,
        };
        // 手册很长，每一轮都一样，所以缓存下来。
        let system = BetaTextBlockParam::new(system).cache_control(BetaCacheControl::ephemeral());
        // 转发的服务不一定认识测试中的功能，只对官方的地址用。
        let official = service.url == OFFICIAL;
        let mut thinking = BetaThinkingConfigAdaptive::new();
        if official {
            thinking = thinking.display(BetaThinkingDisplayMode::Updates);
        }
        let mut params = MessageCreateParams::new(
            Model::from(service.model.as_str()),
            Vec::<BetaMessageParam>::new(),
            64_000,
        )
        .system([system])
        .cache_control(BetaCacheControl::ephemeral())
        .thinking(thinking)
        .output_config(BetaOutputConfig::new().effort(effort));
        if official {
            params = params
                .add_beta("thinking-display-updates-2026-08-18")
                .add_beta("server-side-fallback-2026-07-01")
                .fallbacks(BetaFallbacksParam::Default);
        }
        for tool in tools {
            let schema = BetaToolInputSchema::try_from(tool.input.clone())
                .map_err(|e| Failure::new(format!("工具 {} 的参数有误：{e}", tool.name)))?;
            let mut tool = BetaTool::new(tool.name, schema).description(tool.about);
            if official {
                tool = tool.eager_input_streaming(true);
            }
            params = params.add_tool(tool);
        }
        Ok(Self { client, params })
    }

    pub fn add(&mut self, input: Vec<Input>) {
        // 几个工具的结果要放在同一条消息里，而且排在文字前面。
        let (results, texts): (Vec<_>, Vec<_>) =
            input.into_iter().partition(|i| matches!(i, Input::Result { .. }));
        let mut blocks: Vec<BetaContentBlockParam> = Vec::new();
        for i in results.into_iter().chain(texts) {
            match i {
                Input::User(text) => blocks.push(BetaContentBlockParam::text(text)),
                Input::Result { id, text, failed } => {
                    let result = BetaToolResultBlockParam::new(id).content(text);
                    blocks.push(if failed { result.is_error(true) } else { result }.into());
                }
                Input::Picture { about, data } => {
                    let kind = match picture_kind(&data) {
                        "image/jpeg" => BetaBase64ImageSourceMediaType::Jpeg,
                        "image/gif" => BetaBase64ImageSourceMediaType::Gif,
                        "image/webp" => BetaBase64ImageSourceMediaType::WebP,
                        _ => BetaBase64ImageSourceMediaType::Png,
                    };
                    let data = BASE64_STANDARD.encode(&data);
                    let source = BetaImageBlockParamSource::base64(data, kind);
                    blocks.push(BetaContentBlockParam::text(about));
                    blocks.push(BetaContentBlockParam::image(source));
                }
            }
        }
        self.push(BetaMessageParam::user(blocks));
    }

    pub fn messages(&self) -> Value {
        serde_json::to_value(&self.params.messages).expect("能发出去的都能写成 JSON")
    }

    pub fn restore(&mut self, messages: Vec<Value>) {
        self.params.messages = messages.into_iter().map(BetaMessageParam::from_raw).collect();
    }

    fn push(&mut self, message: impl Into<BetaMessageParam>) {
        self.params.messages.push(message.into());
    }

    pub async fn turn(&mut self, on: &mut (impl FnMut(Delta) + ?Sized)) -> Result<Reply, Failure> {
        let call = self.client.beta().messages().create_stream(&self.params);
        let mut stream = call.accumulate().await.map_err(call_failed)?;
        while let Some(event) = stream.try_next().await.map_err(stream_failed)? {
            match &event {
                BetaMessageStreamEvent::ContentBlockStart(start) => {
                    if let BetaContentBlockStartEventContentBlock::ToolUse(tool) =
                        &start.content_block
                    {
                        on(Delta::Call(tool.name.clone()));
                    }
                }
                BetaMessageStreamEvent::ContentBlockDelta(event) => match &event.delta {
                    BetaContentBlockDelta::Thinking(d) => on(Delta::Note(d.thinking.clone())),
                    BetaContentBlockDelta::InputJson(d) => on(Delta::Args(d.partial_json.clone())),
                    _ => {}
                },
                _ => {}
            }
        }
        let mut message = stream.final_message().await.map_err(stream_failed)?;
        let usage = &message.usage;
        let tokens = usage.input_tokens
            + usage.output_tokens
            + usage.cache_read_input_tokens.unwrap_or(0)
            + usage.cache_creation_input_tokens.unwrap_or(0);

        // 换过模型时，前一个模型的思考和工具调用不能再发回去；空的文字也不能发。
        let last = message.content.iter().rposition(|b| b.kind() == "fallback");
        let mut at = 0;
        message.content.retain(|block| {
            let before = last.is_some_and(|last| at < last);
            at += 1;
            match block {
                BetaContentBlock::Text(text) => !text.text.is_empty(),
                BetaContentBlock::Thinking(_)
                | BetaContentBlock::RedactedThinking(_)
                | BetaContentBlock::ToolUse(_) => !before,
                other if other.kind() == "connector_text" => !before,
                _ => true,
            }
        });

        let stop = match &message.stop_reason {
            Some(BetaStopReason::EndTurn | BetaStopReason::StopSequence) => Stop::Done,
            Some(BetaStopReason::ToolUse) => Stop::Tools,
            Some(BetaStopReason::PauseTurn) => Stop::Pause,
            Some(BetaStopReason::MaxTokens) => Stop::Length,
            Some(BetaStopReason::Refusal) => Stop::Refused,
            Some(BetaStopReason::ModelContextWindowExceeded) => Stop::Full,
            other => Stop::Other(format!("{other:?}")),
        };
        let calls = message.tool_uses().map(|c| Call {
            id: c.id.clone(),
            name: c.name.clone(),
            input: c.input.clone(),
        });
        let reply = Reply { text: message.text(), calls: calls.collect(), stop, tokens };
        // 没说完就停下的，工具调用可能只有一半，不留在对话里。
        if matches!(reply.stop, Stop::Done | Stop::Tools | Stop::Pause)
            && !message.content.is_empty()
        {
            self.push(message);
        }
        Ok(reply)
    }
}

fn call_failed(error: CallError) -> Failure {
    match &error {
        CallError::Api(e) => api_failed(e.kind(), e.is_retryable(), e.message(), &error),
        CallError::Timeout(_) => Failure::again("大模型很久没有回应"),
        CallError::Connection(e) => Failure::again(format!("连不上大模型（{}）", cause(e))),
        _ => Failure::new(format!("大模型出错：{error}")),
    }
}

fn stream_failed(error: StreamError) -> Failure {
    match &error {
        StreamError::Event(e) => api_failed(e.kind(), e.is_retryable(), None, &error),
        StreamError::Timeout(_) | StreamError::Connection(_) => {
            Failure::again("和大模型的连接断了")
        }
        _ => Failure::new(format!("大模型出错：{error}")),
    }
}

fn api_failed(
    kind: ApiErrorKind,
    again: bool,
    message: Option<&str>,
    all: &dyn std::fmt::Display,
) -> Failure {
    let detail = message.map_or_else(|| all.to_string(), str::to_string);
    match kind {
        ApiErrorKind::Authentication => Failure::key("大模型的 key 不对，或者已经失效"),
        ApiErrorKind::PermissionDenied => {
            Failure::key(format!("这个 key 没有权限用这个模型：{detail}"))
        }
        ApiErrorKind::NotFound => {
            Failure::new(format!("大模型的地址或模型名不对：{detail}"))
        }
        ApiErrorKind::RateLimit => Failure::again("大模型说请求太多，要等一会儿"),
        _ if again => Failure::again(format!("大模型的服务暂时有问题：{detail}")),
        _ => Failure::new(format!("大模型不接受这次请求：{detail}")),
    }
}

#[cfg(test)]
mod tests {
    use anthropic::transport::mock::MockHttpClient;
    use serde_json::json;

    use super::*;
    use crate::settings::Kind;

    fn chat(api: &MockHttpClient) -> Chat {
        let service = Service {
            kind: Kind::Anthropic,
            url: OFFICIAL.into(),
            model: "claude-opus-5-6".into(),
            key: None,
            effort: None,
        };
        let input = json!({"type": "object", "properties": {}, "additionalProperties": false});
        let tools = [Tool { name: "test", about: "测试", input }];
        let mut chat = Chat::new(&service, None, "手册", &tools).unwrap();
        chat.client = api.client();
        chat.add(vec![Input::User("你好".into())]);
        chat
    }

    fn events(content: Vec<Value>, stop: &str) -> Vec<(String, Value)> {
        let usage = json!({"input_tokens": 1, "output_tokens": 1});
        let mut all = vec![json!({"type": "message_start", "message": {
            "id": "m", "type": "message", "role": "assistant", "model": "claude-opus-5-6",
            "content": [], "stop_reason": null, "stop_sequence": null, "usage": usage,
        }})];
        for (i, block) in content.into_iter().enumerate() {
            all.push(json!({"type": "content_block_start", "index": i, "content_block": block}));
            all.push(json!({"type": "content_block_stop", "index": i}));
        }
        all.push(json!({"type": "message_delta", "usage": {"output_tokens": 1},
            "delta": {"stop_reason": stop, "stop_sequence": null}}));
        all.push(json!({"type": "message_stop"}));
        all.into_iter().map(|e| (e["type"].as_str().unwrap().to_string(), e)).collect()
    }

    fn block(on: &str, id: &str) -> Value {
        match on {
            "thinking" => json!({"type": on, "thinking": "", "signature": id}),
            "tool_use" => json!({"type": on, "id": id, "name": "test", "input": {}}),
            "fallback" => json!({"type": on, "from": {"model": "claude-opus-5-6"},
                "to": {"model": "claude-opus-4-8"},
                "trigger": {"type": "refusal", "category": "cyber"}}),
            _ => json!({"type": "text", "text": id}),
        }
    }

    #[tokio::test]
    async fn official_request() {
        let api = MockHttpClient::new();
        api.push_events(events(vec![block("text", "好")], "end_turn"));
        let reply = chat(&api).turn(&mut |_| {}).await.unwrap();
        assert_eq!((reply.text.as_str(), reply.stop), ("好", Stop::Done));
        let sent = api.last_request();
        let betas = sent.header("anthropic-beta").unwrap();
        assert!(betas.contains("server-side-fallback-2026-07-01"));
        assert!(betas.contains("thinking-display-updates-2026-08-18"));
        let body = sent.json();
        assert_eq!(body["fallbacks"], "default");
        assert_eq!(body["thinking"], json!({"type": "adaptive", "display": "updates"}));
        assert_eq!(body["output_config"], json!({"effort": "medium"}));
        assert_eq!(body["system"][0]["cache_control"], json!({"type": "ephemeral"}));
        assert_eq!(body["cache_control"], json!({"type": "ephemeral"}));
        assert_eq!(body["tools"][0]["eager_input_streaming"], true);
        assert_eq!(body["stream"], true);
        assert!(body.get("temperature").is_none());
    }

    /// 换过模型的回答：前一个模型的思考和工具调用不执行，也不发回去。
    #[tokio::test]
    async fn fallback_turn() {
        let api = MockHttpClient::new();
        let content = vec![
            block("thinking", "a"),
            block("text", "先"),
            block("tool_use", "old"),
            block("fallback", ""),
            block("thinking", "b"),
            block("tool_use", "new"),
        ];
        api.push_events(events(content, "tool_use"));
        api.push_events(events(vec![block("text", "好")], "end_turn"));
        let mut chat = chat(&api);
        let reply = chat.turn(&mut |_| {}).await.unwrap();
        let ids: Vec<_> = reply.calls.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["new"]);
        chat.add(vec![
            Input::User("快点".into()),
            Input::Result { id: "new".into(), text: "通过".into(), failed: false },
        ]);
        chat.turn(&mut |_| {}).await.unwrap();
        let messages = api.last_request().json()["messages"].take();
        let kinds = |m: &Value| -> Vec<String> {
            let blocks = m["content"].as_array().unwrap().iter();
            blocks.map(|b| b["type"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(kinds(&messages[1]), ["text", "fallback", "thinking", "tool_use"]);
        assert_eq!(kinds(&messages[2]), ["tool_result", "text"]);

        // 存下来再接着说，发出去的要一模一样，否则思考的部分会作废。
        let saved: Value = serde_json::from_str(&chat.messages().to_string()).unwrap();
        api.push_events(events(vec![block("text", "好")], "end_turn"));
        let mut again = self::chat(&api);
        again.restore(saved.as_array().unwrap().clone());
        again.add(vec![Input::User("继续".into())]);
        again.turn(&mut |_| {}).await.unwrap();
        let sent = api.last_request().json()["messages"].take();
        assert_eq!(sent.as_array().unwrap()[..3], messages.as_array().unwrap()[..]);
    }

    /// 被截断的回答里，工具调用可能只有一半。
    #[tokio::test]
    async fn cut_off_turn_is_dropped() {
        let api = MockHttpClient::new();
        api.push_events(events(vec![block("tool_use", "half")], "max_tokens"));
        let mut chat = chat(&api);
        assert_eq!(chat.turn(&mut |_| {}).await.unwrap().stop, Stop::Length);
        assert_eq!(chat.params.messages.len(), 1);
    }

    #[tokio::test]
    async fn bad_key() {
        let api = MockHttpClient::new();
        let error = json!({"type": "error", "error":
            {"type": "authentication_error", "message": "invalid x-api-key"}});
        api.push_json(401, error.to_string());
        assert!(chat(&api).turn(&mut |_| {}).await.unwrap_err().key);
    }
}
