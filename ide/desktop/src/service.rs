//! Only the desktop process opens credentials and transfers recordings.
//! Chat with project context goes through the X strand and its xhost grants.
use base64::prelude::{Engine, BASE64_STANDARD};
use reqwest::{multipart, redirect::Policy, Client, RequestBuilder, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::oneshot;
use x_keys::{Keys, Secret};
type Result<T> = std::result::Result<T, String>;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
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
            keyed: false,
        };
        let (_, local) = v.destination()?;
        v.keyed = !local || !r["secret"].as_str().unwrap_or("").trim().is_empty();
        v.address()?;
        Ok(v)
    }
    fn destination(&self) -> Result<(String, bool)> {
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
        if self.keyed && u.scheme() != "https" {
            return Err("使用 API key 必须通过 HTTPS。本机 HTTP 服务请留空凭据。".into());
        }
        let to = format!(
            "{host}:{}",
            u.port_or_known_default().ok_or("地址缺少端口。")?
        );
        Ok((x_keys::check(&self.id, &to)?, local))
    }
    pub fn address(&self) -> Result<(String, bool)> {
        let (to, local) = self.destination()?;
        if !self.keyed && !local {
            return Err("远程模型需要绑定凭据，请重新配置。".into());
        }
        Ok((to, local))
    }
    pub fn secret(&self, group: &str) -> Result<Option<Secret>> {
        Ok(self.credential(group, false, None)?.1)
    }
    pub fn credential(
        &self,
        group: &str,
        creating: bool,
        fresh: Option<Secret>,
    ) -> Result<(String, Option<Secret>)> {
        let (to, _) = self.address()?;
        if !self.keyed {
            return Ok((to, None));
        }
        if let Some(key) = fresh {
            return Ok((to, Some(key)));
        }
        if creating {
            return Err("请填写新厂商的 API key。".into());
        }
        match Keys::open(group)?.get(&self.id)? {
            Some((key, bound)) if bound == to => Ok((to, Some(key))),
            Some(_) => Err("凭据绑定的地址不同，请重新设置。".into()),
            None => Err("请填写这家厂商的 API key。".into()),
        }
    }
}

#[derive(Deserialize)]
struct PlannedHeader {
    name: String,
    value: String,
}

#[derive(Deserialize)]
struct Transport {
    headers: Vec<PlannedHeader>,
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

// Yield between chunks so the control task can drop the transport even on fast loopback.
// Bytes already accepted by the network stack cannot be withdrawn.
fn upload(data: Vec<u8>) -> reqwest::Body {
    let chunks = futures_util::stream::unfold(bytes::Bytes::from(data), |mut data| async move {
        if data.is_empty() {
            return None;
        }
        tokio::task::yield_now().await;
        let block = data.split_to(data.len().min(16 * 1024));
        Some((Ok::<_, std::io::Error>(block), data))
    });
    reqwest::Body::wrap_stream(chunks)
}

fn http() -> Result<Client> {
    Client::builder()
        .redirect(Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|_| "无法创建模型连接。".into())
}
impl Service {
    // The settings strand supplies std.net header templates, never the secret.
    // Restrict the slots independently of the selected protocol and reject an
    // extra or missing credential before sending anything.
    fn headers(&self, plan: &Transport, endpoint: &Url) -> Result<reqwest::header::HeaderMap> {
        use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
        const INVALID: &str = "接口请求头或凭据引用无效。";
        let mut headers = HeaderMap::new();
        let mut filled = false;
        if plan.headers.len() > 2 || self.key.is_some() != self.vendor.keyed {
            return Err(INVALID.into());
        }
        for spec in &plan.headers {
            let name = HeaderName::from_lowercase(spec.name.as_bytes()).map_err(|_| INVALID)?;
            let value = match spec.name.as_str() {
                "authorization" | "x-api-key" => {
                    let prefix = if spec.name == "authorization" {
                        "Bearer "
                    } else {
                        ""
                    };
                    if filled
                        || endpoint.scheme() != "https"
                        || spec.value != format!("{prefix}\u{1}{}\u{1}", self.vendor.id)
                    {
                        return Err(INVALID.into());
                    }
                    let key = self.key.as_ref().ok_or(INVALID)?;
                    let mut value = HeaderValue::from_str(&format!("{prefix}{}", key.expose()))
                        .map_err(|_| INVALID)?;
                    value.set_sensitive(true);
                    filled = true;
                    value
                }
                // No arbitrary routing, framing, proxy, or cookie headers.
                n if n.strip_suffix("-version").is_some_and(|p| {
                    !p.is_empty() && p.bytes().all(|c| c.is_ascii_lowercase())
                }) && (1..=32).contains(&spec.value.len())
                    && spec
                        .value
                        .bytes()
                        .all(|c| c.is_ascii_digit() || c == b'-' || c == b'.') =>
                {
                    HeaderValue::from_str(&spec.value).map_err(|_| INVALID)?
                }
                _ => return Err(INVALID.into()),
            };
            if headers.insert(name, value).is_some() {
                return Err(INVALID.into());
            }
        }
        if filled != self.vendor.keyed {
            return Err(INVALID.into());
        }
        Ok(headers)
    }

    async fn send(&self, req: RequestBuilder) -> Result<String> {
        let mut res = req
            .send()
            .await
            .map_err(|_| "连接模型失败，请检查网络与接口地址。")?;
        if !res.status().is_success() {
            return Err(format!(
                "服务返回 {}，请检查凭据、模型和额度。",
                res.status()
            ));
        }
        let mut body = Vec::new();
        const LIMIT: usize = 4 * 1024 * 1024;
        while let Some(chunk) = res.chunk().await.map_err(|_| "响应未读完。")? {
            if chunk.len() > LIMIT - body.len() {
                return Err("响应过大。".into());
            }
            body.extend_from_slice(&chunk);
        }
        String::from_utf8(body).map_err(|_| "响应不是 UTF-8。".into())
    }

    fn transfer(
        &self,
        list: bool,
        voice: bool,
        wav: Option<Vec<u8>>,
        cancel: oneshot::Receiver<()>,
    ) -> Result<Value> {
        let plan: Transport = serde_json::from_value(self.settings.call(
            "prepare",
            json!({
                "link":{"id":self.vendor.id,"url":self.vendor.url,"anthropic":self.vendor.anthropic,
                        "keyed":self.vendor.keyed,"effort":self.effort},
                "model":self.model,"list":list,"voice":voice,"chat":self.chat_audio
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

        // One runtime per transfer. Dropping the request also shuts down its connection tasks.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "无法启动模型连接。")?;
        let response = runtime.block_on(async {
            let req = self.request(&plan, endpoint, wav)?;
            let request = self.send(req);
            tokio::select! {
                biased;
                _ = cancel => Err("请求已取消。".into()),
                data = request => data,
            }
        });
        runtime.shutdown_background();
        let data = response?;
        self.parse(&plan, data)
    }

    fn request(
        &self,
        plan: &Transport,
        endpoint: Url,
        wav: Option<Vec<u8>>,
    ) -> Result<RequestBuilder> {
        let headers = self.headers(plan, &endpoint)?;
        let client = http()?;
        let req = match plan.format.as_str() {
            "get" => client.get(endpoint),
            "multipart" => {
                let audio = wav.ok_or("缺少录音数据。")?;
                let len = audio.len() as u64;
                let part = multipart::Part::stream_with_length(upload(audio), len)
                    .file_name("speech.wav")
                    .mime_str("audio/wav")
                    .map_err(|_| "音频格式错误。")?;
                client.post(endpoint).multipart(
                    multipart::Form::new()
                        .text("model", plan.body.clone())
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
                    let encoded = serde_json::to_vec(&body).map_err(|_| "请求编码失败。")?;
                    client
                        .post(endpoint)
                        .header(reqwest::header::CONTENT_TYPE, "application/json")
                        .header(reqwest::header::CONTENT_LENGTH, encoded.len())
                        .body(upload(encoded))
                } else {
                    client.post(endpoint).json(&body)
                }
            }
            _ => return Err("不支持的传输格式。".into()),
        };
        Ok(req.headers(headers))
    }

    fn parse(&self, plan: &Transport, data: String) -> Result<Value> {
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
    pub fn probe(&self, list: bool, voice: bool, cancel: oneshot::Receiver<()>) -> Result<Value> {
        let wav = (voice && !list).then(||{
            // One second of generated PCM silence. Do not open the microphone.
            let mut wav=b"RIFF\x24\x7d\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\0\x7d\0\0".to_vec();
            wav.resize(32044, 0);
            wav
        });
        self.transfer(list, voice, wav, cancel)
    }
    pub fn transcribe(&self, wav: Vec<u8>, cancel: oneshot::Receiver<()>) -> Result<String> {
        let response = self.transfer(false, true, Some(wav), cancel)?;
        Ok(response["text"]
            .as_str()
            .ok_or("缺少转写结果。")?
            .to_owned())
    }
}
