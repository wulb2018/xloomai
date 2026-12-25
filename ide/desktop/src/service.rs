//! Only the desktop process opens credentials and transfers recordings.
//! Chat with project context goes through the X strand and its xhost grants.
use base64::prelude::{Engine, BASE64_STANDARD};
use reqwest::{
    blocking::{multipart, Client, RequestBuilder},
    redirect::Policy,
    Url,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{io::Read, time::Duration};
use x_keys::{Keys, Secret};
type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Serialize, Deserialize)]
pub struct Vendor {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub anthropic: bool,
    #[serde(default)]
    pub keyed: bool,
}

impl Vendor {
    pub fn custom(id: String, r: &Value) -> Result<Self> {
        let name = r["name"].as_str().unwrap_or("").trim();
        if name.is_empty() || name.len() > 128 {
            return Err("请填写厂商名。".into());
        }
        let anthropic = r["anthropic"] == true;
        let raw = r["url"].as_str().unwrap_or("").trim().trim_end_matches('/');
        let mut base = raw;
        for suffix in [
            "/chat/completions",
            "/audio/transcriptions",
            "/models",
            "/messages",
        ] {
            if let Some(v) = raw.strip_suffix(suffix) {
                base = v;
                break;
            }
        }
        let url = if anthropic {
            format!("{}/v1/messages", base.trim_end_matches("/v1"))
        } else {
            format!("{base}/chat/completions")
        };
        let mut v = Self {
            id,
            name: name.into(),
            url,
            anthropic,
            keyed: true,
        };
        let (_, local) = v.address()?;
        v.keyed = !local || !r["secret"].as_str().unwrap_or("").trim().is_empty();
        if v.keyed && Url::parse(&v.url).is_ok_and(|u| u.scheme() != "https") {
            return Err("使用 API key 必须通过 HTTPS。本机 HTTP 服务请留空凭据。".into());
        }
        Ok(v)
    }
    pub fn address(&self) -> Result<(String, bool)> {
        let u = Url::parse(&self.url).map_err(|_| "请填写完整的接口地址。")?;
        let host = u.host_str().ok_or("地址缺少主机名。")?;
        let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
        if !(u.scheme() == "https" || local && u.scheme() == "http")
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
        {
            return Err("请使用 HTTPS，不要在地址中放入凭据、查询或片段。仅本机可用 HTTP。".into());
        }
        let to = format!(
            "{host}:{}",
            u.port_or_known_default().ok_or("地址缺少端口。")?
        );
        Ok((x_keys::check(&self.id, &to)?, local))
    }
    pub fn secret(&self, group: &str) -> Result<Option<Secret>> {
        let (to, local) = self.address()?;
        if !self.keyed && local {
            return Ok(None);
        }
        match Keys::open(group)?.get(&self.id)? {
            Some((key, bound)) if bound == to => Ok(Some(key)),
            Some(_) => Err("凭据绑定的地址不同，请重新设置。".into()),
            None => Err("请填写这家厂商的 API key。".into()),
        }
    }
    fn base(&self) -> &str {
        self.url
            .strip_suffix(if self.anthropic {
                "/messages"
            } else {
                "/chat/completions"
            })
            .unwrap_or(&self.url)
    }
}

pub struct Service {
    pub vendor: Vendor,
    pub model: String,
    pub key: Option<Secret>,
    pub chat_audio: bool,
    pub seconds: u64,
    pub effort: String,
}

fn http() -> Result<Client> {
    Client::builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|_| "无法创建模型连接。".into())
}
impl Service {
    fn send(&self, mut req: RequestBuilder) -> Result<Value> {
        if self.vendor.anthropic {
            req = req.header("anthropic-version", "2023-06-01");
        }
        if let Some(key) = &self.key {
            req = if self.vendor.anthropic {
                req.header("x-api-key", key.expose())
            } else {
                req.bearer_auth(key.expose())
            };
        }
        let res = req
            .send()
            .map_err(|_| "连接模型失败，请检查网络与接口地址。")?;
        if !res.status().is_success() {
            return Err(format!(
                "服务返回 {}，请检查凭据、模型和额度。",
                res.status()
            ));
        }
        let mut body = Vec::new();
        const LIMIT: u64 = 4 * 1024 * 1024;
        res.take(LIMIT + 1)
            .read_to_end(&mut body)
            .map_err(|_| "响应未读完。")?;
        if body.len() as u64 > LIMIT {
            return Err("响应过大。".into());
        }
        serde_json::from_slice(&body).map_err(|_| "服务未返回有效的 JSON。".into())
    }
    fn echoes_key(&self, text: &str) -> bool {
        self.key
            .as_ref()
            .is_some_and(|key| text.contains(key.expose()))
    }
    pub fn probe(&self, list: bool, voice: bool) -> Result<Value> {
        if list {
            let res = self.send(http()?.get(format!("{}/models", self.vendor.base())))?;
            let ids: Vec<_> = res["data"]
                .as_array()
                .ok_or("未找到模型列表，请手动填写。")?
                .iter()
                .filter_map(|item| item["id"].as_str())
                .filter(|s| s.len() <= 256 && !self.echoes_key(s))
                .take(2000)
                .collect();
            if ids.is_empty() {
                return Err("列表为空，请手动填写。".into());
            }
            return Ok(json!({"models":ids}));
        }
        if voice {
            // One second of generated silence. Never open the user's microphone here.
            let mut wav=b"RIFF\x24\x7d\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\0\x7d\0\0".to_vec();
            wav.resize(32044, 0);
            self.transcribe(wav)?;
            return Ok(json!({"status":"接口已接受静音样本。"}));
        }
        let mut body = json!({"model":self.model,"messages":[{"role":"user","content":"请只回答 OK"}],"max_tokens":256,"stream":false});
        if self.vendor.anthropic && !self.effort.is_empty() {
            body["output_config"] = json!({"effort":self.effort});
        }
        let res = self.send(http()?.post(&self.vendor.url).json(&body))?;
        if !res["content"].is_array() && !res["choices"][0]["message"].is_object() {
            return Err("未收到有效的对话回答。".into());
        }
        Ok(json!({"status":"模型已响应。"}))
    }
    pub fn transcribe(&self, wav: Vec<u8>) -> Result<String> {
        let client = http()?;
        let req = if self.chat_audio {
            let sound = format!("data:audio/wav;base64,{}", BASE64_STANDARD.encode(wav));
            client.post(&self.vendor.url).json(&json!({"model":self.model,"stream":false,
                "messages":[{"role":"user","content":[{"type":"input_audio","input_audio":{"data":sound}}]}]}))
        } else {
            let part = multipart::Part::bytes(wav)
                .file_name("speech.wav")
                .mime_str("audio/wav")
                .map_err(|_| "音频格式错误。")?;
            client
                .post(format!("{}/audio/transcriptions", self.vendor.base()))
                .multipart(
                    multipart::Form::new()
                        .text("model", self.model.clone())
                        .part("file", part),
                )
        };
        let res = self.send(req)?;
        let text = if self.chat_audio {
            &res["choices"][0]["message"]["content"]
        } else {
            &res["text"]
        };
        let text = text.as_str().ok_or("语音服务没有返回文字。")?.trim();
        if self.echoes_key(text) {
            return Err("服务意外返回了凭据，已丢弃响应。".into());
        }
        Ok(text.into())
    }
}
