//! OpenAI 兼容的 `chat/completions`。各家的实现有出入，所以只用最基本的字段，读回答时也不挑剔。

use base64::prelude::{Engine, BASE64_STANDARD};
use reqwest::StatusCode;
use serde_json::{json, Value};
use x_keys::Secret;

use super::{cause, picture_kind, Call, Delta, Failure, Input, Reply, Stop, Tool};
use crate::settings::Service;

pub struct Chat {
    http: reqwest::Client,
    url: String,
    secret: Option<Secret>,
    model: String,
    messages: Vec<Value>,
    tools: Vec<Value>,
}

/// 联网用的客户端。跟着系统的代理走；不跟着跳转，免得把 key 带到别的地址。
pub fn client() -> Result<reqwest::Client, Failure> {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(20))
        .read_timeout(std::time::Duration::from_secs(300))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| Failure::new(format!("准备联网时出错：{e}")))
}

pub fn send_failed(e: reqwest::Error) -> Failure {
    // 错误里带着网址，去掉以后才好读。
    let e = e.without_url();
    if e.is_timeout() {
        return Failure::again("等了太久，服务没有回答");
    }
    let what = if e.is_connect() { "连不上服务" } else { "连接断了" };
    Failure::again(format!("{what}（{}）", cause(&e)))
}

/// 不成功的回答换成给用户看的原因。
pub async fn refused(response: reqwest::Response) -> Failure {
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    let detail = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().or(v["message"].as_str()).map(str::to_string))
        .unwrap_or_else(|| body.chars().take(300).collect());
    match status {
        StatusCode::UNAUTHORIZED => Failure::key("key 不对，或者已经失效"),
        StatusCode::PAYMENT_REQUIRED => Failure::new("账户余额不足，充值以后再试"),
        StatusCode::FORBIDDEN => Failure::key(format!("这个 key 没有权限：{detail}")),
        StatusCode::TOO_MANY_REQUESTS => Failure::again(format!("请求太多，要等一会儿：{detail}")),
        s if s.is_server_error() => Failure::again(format!("服务暂时有问题：{detail}")),
        s if s.is_redirection() => Failure::new("地址不对：服务要求跳转到别处"),
        _ => Failure::new(format!("服务不接受这次请求（{}）：{detail}", status.as_u16())),
    }
}

pub async fn list(service: &Service, secret: Option<Secret>) -> Result<Vec<String>, Failure> {
    let mut request = client()?.get(format!("{}/models", service.url));
    if let Some(secret) = &secret {
        request = request.bearer_auth(secret.expose());
    }
    let response = request.send().await.map_err(send_failed)?;
    if !response.status().is_success() {
        return Err(refused(response).await);
    }
    let body: Value = response.json().await.map_err(send_failed)?;
    let all = body["data"].as_array().ok_or_else(|| Failure::new("服务没有给出模型的列表"))?;
    let mut names: Vec<_> = all.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect();
    names.sort();
    names.dedup();
    Ok(names)
}

impl Chat {
    pub fn new(
        service: &Service,
        secret: Option<Secret>,
        system: &str,
        tools: &[Tool],
    ) -> Result<Self, Failure> {
        let tools = tools.iter().map(|t| {
            json!({"type": "function", "function": {
                "name": t.name, "description": t.about, "parameters": t.input,
            }})
        });
        Ok(Self {
            http: client()?,
            url: format!("{}/chat/completions", service.url),
            secret,
            model: service.model.clone(),
            messages: vec![json!({"role": "system", "content": system})],
            tools: tools.collect(),
        })
    }

    pub fn add(&mut self, input: Vec<Input>) {
        let (results, texts): (Vec<_>, Vec<_>) =
            input.into_iter().partition(|i| matches!(i, Input::Result { .. }));
        for i in results.into_iter().chain(texts) {
            self.messages.push(match i {
                Input::User(text) => json!({"role": "user", "content": text}),
                Input::Result { id, text, .. } => {
                    json!({"role": "tool", "tool_call_id": id, "content": text})
                }
                Input::Picture { about, data } => {
                    let kind = picture_kind(&data);
                    let url = format!("data:{kind};base64,{}", BASE64_STANDARD.encode(&data));
                    json!({"role": "user", "content": [
                        {"type": "text", "text": about},
                        {"type": "image_url", "image_url": {"url": url}},
                    ]})
                }
            });
        }
    }

    pub fn messages(&self) -> Value {
        self.messages[1..].into()
    }

    pub fn restore(&mut self, messages: Vec<Value>) {
        self.messages.truncate(1);
        self.messages.extend(messages);
    }

    pub fn drop_pictures(&mut self) -> bool {
        let mut had = false;
        for m in self.messages.iter_mut().rev().take_while(|m| m["role"] != "assistant") {
            if m["content"].is_array() {
                m["content"] = "（这里本来有一张图，但是你不会看图）".into();
                had = true;
            }
        }
        had
    }

    pub async fn turn(&mut self, on: &mut (impl FnMut(Delta) + ?Sized)) -> Result<Reply, Failure> {
        let body = json!({
            "model": self.model, "messages": self.messages, "tools": self.tools,
            "stream": true, "stream_options": {"include_usage": true},
        });
        let mut request = self.http.post(&self.url).json(&body);
        if let Some(secret) = &self.secret {
            request = request.bearer_auth(secret.expose());
        }
        let mut response = request.send().await.map_err(send_failed)?;
        if !response.status().is_success() {
            return Err(refused(response).await);
        }
        let mut read = Reading::default();
        let mut rest = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(send_failed)? {
            rest.extend_from_slice(&chunk);
            // 一行可能分几次到，也可能断在一个汉字中间，所以凑够一行再解。
            while let Some(end) = rest.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = rest.drain(..=end).collect();
                read.line(&String::from_utf8_lossy(&line), on)?;
            }
        }
        read.line(&String::from_utf8_lossy(&rest), on)?;
        let (reply, message) = read.finish()?;
        if matches!(reply.stop, Stop::Done | Stop::Tools) {
            self.messages.push(message);
        }
        Ok(reply)
    }
}

/// 把一段一段的回答拼起来。
#[derive(Default)]
struct Reading {
    text: String,
    /// 思考的内容。DeepSeek 要求带工具的请求把它原样传回去，少了就报 400。没收到过就不传。
    thinking: Option<String>,
    calls: Vec<(String, String, String)>,
    finish: Option<String>,
    tokens: i64,
}

impl Reading {
    fn line(&mut self, line: &str, on: &mut (impl FnMut(Delta) + ?Sized)) -> Result<(), Failure> {
        let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else { return Ok(()) };
        if data == "[DONE]" || data.is_empty() {
            return Ok(());
        }
        let v: Value = serde_json::from_str(data)
            .map_err(|_| Failure::again("大模型的回答不是规定的格式"))?;
        if let Some(why) = v["error"]["message"].as_str() {
            return Err(Failure::again(format!("大模型出错：{why}")));
        }
        if let Some(n) = v["usage"]["total_tokens"].as_i64() {
            self.tokens = n;
        }
        let choice = &v["choices"][0];
        if let Some(why) = choice["finish_reason"].as_str() {
            self.finish = Some(why.to_string());
        }
        let delta = &choice["delta"];
        if let Some(text) = delta["content"].as_str() {
            self.text.push_str(text);
        }
        if let Some(more) = delta["reasoning_content"].as_str() {
            self.thinking.get_or_insert_default().push_str(more);
        }
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            // 有的服务不写序号，那就接在最后一个后面，除非带着新的编号。
            let id = call["id"].as_str().unwrap_or("");
            let at = match call["index"].as_u64() {
                Some(n) => n as usize,
                None if self.calls.is_empty() => 0,
                None if !id.is_empty() && self.calls.last().is_some_and(|c| c.0 != id) => {
                    self.calls.len()
                }
                None => self.calls.len() - 1,
            };
            if at > self.calls.len() {
                return Err(Failure::again("大模型的回答不是规定的格式"));
            }
            if at == self.calls.len() {
                self.calls.push(Default::default());
            }
            let slot = &mut self.calls[at];
            if !id.is_empty() {
                slot.0 = id.to_string();
            }
            if let Some(name) = call["function"]["name"].as_str().filter(|n| !n.is_empty()) {
                slot.1 = name.to_string();
                on(Delta::Call(name.to_string()));
            }
            if let Some(args) = call["function"]["arguments"].as_str() {
                slot.2.push_str(args);
                on(Delta::Args(args.to_string()));
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<(Reply, Value), Failure> {
        let Some(finish) = self.finish else {
            return Err(Failure::again("大模型的回答没有说完，连接就断了"));
        };
        let stop = match finish.as_str() {
            // 有的服务要调用工具时也写 stop。
            "stop" | "tool_calls" | "function_call" if !self.calls.is_empty() => Stop::Tools,
            "stop" | "tool_calls" | "function_call" => Stop::Done,
            "length" => Stop::Length,
            "content_filter" => Stop::Refused,
            "insufficient_system_resource" => {
                return Err(Failure::again("大模型的服务器太忙，中途停下了"));
            }
            other => Stop::Other(other.to_string()),
        };
        let mut message = json!({"role": "assistant", "content": self.text});
        if let Some(thinking) = self.thinking {
            message["reasoning_content"] = thinking.into();
        }
        if !self.calls.is_empty() {
            let calls = self.calls.iter().map(|(id, name, args)| {
                json!({"id": id, "type": "function", "function": {"name": name, "arguments": args}})
            });
            message["tool_calls"] = calls.collect();
        }
        let calls = self.calls.into_iter().map(|(id, name, args)| {
            let args = if args.trim().is_empty() { "{}" } else { &args };
            // 解不开的原样交给后面，由检查参数的地方告诉它写错了。
            let input = serde_json::from_str(args).unwrap_or_else(|_| Value::String(args.into()));
            Call { id, name, input }
        });
        let calls = calls.collect();
        Ok((Reply { text: self.text, calls, stop, tokens: self.tokens }, message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(lines: &[&str]) -> Result<(Reply, Value), Failure> {
        let mut r = Reading::default();
        for l in lines {
            r.line(l, &mut |_| {})?;
        }
        r.finish()
    }

    #[test]
    fn tool_calls_are_joined() {
        let (reply, message) = read(&[
            r#"data: {"choices":[{"delta":{"content":"先看"}}]}"#,
            ": 注释",
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"read_file","arguments":"{\"pa"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"th\":\"x\"}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"b","function":{"name":"test","arguments":""}}]}}]}"#,
            r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            r#"data: {"choices":[],"usage":{"total_tokens":42}}"#,
            "data: [DONE]",
        ])
        .unwrap();
        assert_eq!(reply.stop, Stop::Tools);
        assert_eq!(reply.tokens, 42);
        assert_eq!(reply.calls[0].input, json!({"path": "x"}));
        assert_eq!(reply.calls[1].input, json!({}));
        assert_eq!(message["tool_calls"][0]["function"]["arguments"], r#"{"path":"x"}"#);
    }

    #[test]
    fn thinking_goes_back() {
        let (_, message) = read(&[
            r#"data: {"choices":[{"delta":{"role":"assistant","content":null,"reasoning_content":""}}]}"#,
            r#"data: {"choices":[{"delta":{"content":null,"reasoning_content":"先看"}}]}"#,
            r#"data: {"choices":[{"delta":{"content":null,"reasoning_content":"文件"}}]}"#,
            r#"data: {"choices":[{"delta":{"content":"好"},"finish_reason":"stop"}]}"#,
        ])
        .unwrap();
        let want = json!({"role": "assistant", "content": "好", "reasoning_content": "先看文件"});
        assert_eq!(message, want);
        let (_, message) =
            read(&[r#"data: {"choices":[{"delta":{"content":"好"},"finish_reason":"stop"}]}"#])
                .unwrap();
        assert_eq!(message, json!({"role": "assistant", "content": "好"}));
    }

    #[test]
    fn cut_off_is_a_failure() {
        let cut = read(&[r#"data: {"choices":[{"delta":{"content":"一半"}}]}"#]);
        assert!(cut.unwrap_err().again);
    }

    #[test]
    fn pictures() {
        let service = Service {
            kind: crate::settings::Kind::OpenAi,
            url: "http://127.0.0.1:1".into(),
            model: "m".into(),
            key: None,
            effort: None,
        };
        let mut chat = Chat::new(&service, None, "", &[]).unwrap();
        chat.add(vec![
            Input::Picture { about: "界面".into(), data: vec![0xff, 0xd8, 1] },
            Input::Result { id: "a".into(), text: "好".into(), failed: false },
        ]);
        assert_eq!(chat.messages[1]["role"], "tool");
        assert_eq!(chat.messages[2]["content"][1]["image_url"]["url"], "data:image/jpeg;base64,/9gB");
        assert!(chat.drop_pictures());
        assert!(chat.messages[2]["content"].is_string());
        assert!(!chat.drop_pictures());
    }

    #[test]
    fn calls_without_index() {
        let (reply, _) = read(&[
            r#"data: {"choices":[{"delta":{"tool_calls":[{"id":"a","function":{"name":"test","arguments":"{}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"id":"b","function":{"name":"run","arguments":"{}"}}]},"finish_reason":"stop"}]}"#,
        ])
        .unwrap();
        assert_eq!(reply.stop, Stop::Tools);
        assert_eq!(reply.calls.len(), 2);
    }
}
