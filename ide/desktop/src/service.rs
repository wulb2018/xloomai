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
    pub fn custom(id: String, r: &Value, url: String) -> Result<Self> {
        let name = r["name"].as_str().unwrap_or("").trim();
        if name.is_empty() || name.len() > 128 {
            return Err("请填写厂商名。".into());
        }
        let anthropic = r["anthropic"] == true;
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
}

#[derive(Deserialize)]
struct Transport {
    url: String,
    format: String,
    body: String,
    audio_pointer: String,
    read_as: String,
}

pub struct Service {
    pub settings: crate::bridge::Settings,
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
    fn send(&self, mut req: RequestBuilder) -> Result<String> {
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
        String::from_utf8(body).map_err(|_| "响应不是 UTF-8。".into())
    }

    fn transfer(&self, list: bool, wav: Option<Vec<u8>>) -> Result<Value> {
        let plan: Transport = serde_json::from_value(self.settings.call(
            "prepare",
            json!({
                "link":{"id":self.vendor.id,"url":self.vendor.url,"anthropic":self.vendor.anthropic,
                        "keyed":self.vendor.keyed,"effort":self.effort},
                "model":self.model,"list":list,"voice":wav.is_some(),"chat":self.chat_audio
            }),
        )?)
        .map_err(|_| "无法读取接口请求。")?;

        let mut target = self.vendor.clone();
        target.url.clone_from(&plan.url);
        let original = Url::parse(&self.vendor.url).map_err(|_| "接口地址无效")?;
        let endpoint = Url::parse(&target.url).map_err(|_| "接口地址无效")?;
        if original.origin() != endpoint.origin() || self.vendor.address()? != target.address()? {
            return Err("请求超出已授权地址。".into());
        }

        let client = http()?;
        let req = match plan.format.as_str() {
            "get" => client.get(endpoint),
            "multipart" => {
                let part = multipart::Part::bytes(wav.ok_or("缺少录音数据。")?)
                    .file_name("speech.wav")
                    .mime_str("audio/wav")
                    .map_err(|_| "音频格式错误。")?;
                client.post(endpoint).multipart(
                    multipart::Form::new()
                        .text("model", plan.body)
                        .part("file", part),
                )
            }
            "json" => {
                let mut body: Value =
                    serde_json::from_str(&plan.body).map_err(|_| "请求格式错误。")?;
                if !plan.audio_pointer.is_empty() {
                    let field = body
                        .pointer_mut(&plan.audio_pointer)
                        .ok_or("缺少音频位置。")?;
                    *field = Value::String(format!(
                        "data:audio/wav;base64,{}",
                        BASE64_STANDARD.encode(wav.ok_or("缺少录音数据。")?)
                    ));
                }
                client.post(endpoint).json(&body)
            }
            _ => return Err("不支持的传输格式。".into()),
        };
        let data = self.send(req)?;
        if self
            .key
            .as_ref()
            .is_some_and(|key| data.contains(key.expose()))
        {
            return Err("服务意外返回了凭据，已丢弃响应。".into());
        }
        let reply = self
            .settings
            .call("parse_reply", json!({"kind":plan.read_as,"data":data}))?;
        if let Some(reason) = reply["err"].as_str() {
            return Err(reason.into());
        }
        let raw = reply["ok"].as_str().ok_or("无法读取服务响应。")?;
        if self
            .key
            .as_ref()
            .is_some_and(|key| raw.contains(key.expose()))
        {
            return Err("服务意外返回了凭据，已丢弃响应。".into());
        }
        serde_json::from_str(raw).map_err(|_| "无法解码服务响应。".into())
    }
    pub fn probe(&self, list: bool, voice: bool) -> Result<Value> {
        let wav = (voice && !list).then(||{
            // One second of generated PCM silence. Do not open the microphone.
            let mut wav=b"RIFF\x24\x7d\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\0\x7d\0\0".to_vec();
            wav.resize(32044, 0);
            wav
        });
        self.transfer(list, wav)
    }
    pub fn transcribe(&self, wav: Vec<u8>) -> Result<String> {
        let response = self.transfer(false, Some(wav))?;
        Ok(response["text"]
            .as_str()
            .ok_or("缺少转写结果。")?
            .to_owned())
    }
}
