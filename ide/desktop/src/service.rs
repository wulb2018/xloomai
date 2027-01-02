//! Only the desktop process opens credentials and transfers recordings.
//! Chat with project context goes through the X strand and its xhost grants.
use base64::prelude::{Engine, BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use x_keys::{Keys, Secret};
use x_transfer::{Access, Error as TransportError, Payload, Request, Url};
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
    // Validate the original origin before asking X to complete a service path.
    // Check the resulting URL independently again before any credential lookup.
    pub fn target(url: &str, keyed: bool) -> Result<(String, bool)> {
        let u = Url::parse(url).map_err(|_| x_ide_text::t!("请填写完整的接口地址。"))?;
        let host = u.host_str().ok_or(x_ide_text::t!("地址缺少主机名。"))?;
        let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
        if !(u.scheme() == "https" || local && u.scheme() == "http")
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
        {
            return Err(x_ide_text::t!("请使用 HTTPS，不要在地址中放入凭据、查询或片段。仅本机可用 HTTP。").into());
        }
        if keyed && u.scheme() != "https" {
            return Err(x_ide_text::t!("使用 API key 必须通过 HTTPS。本机 HTTP 服务请留空凭据。").into());
        }
        let to = format!(
            "{host}:{}",
            u.port_or_known_default().ok_or(x_ide_text::t!("地址缺少端口。"))?
        );
        Ok((to, local))
    }
    pub fn address(&self) -> Result<(String, bool)> {
        let (to, local) = Self::target(&self.url, self.keyed)?;
        let to = x_keys::check(&self.id, &to)?;
        if !self.keyed && !local {
            return Err(x_ide_text::t!("远程模型需要绑定凭据，请重新配置。").into());
        }
        Ok((to, local))
    }
    // Reject malformed input while Configuration still accepts another edit.
    // The system provider repeats its validation at the actual write.
    pub fn validate_input(key: &Secret) -> Result<()> {
        let value = key.expose();
        if !(x_keys::MIN_KEY..=x_keys::MAX_KEY).contains(&value.len()) {
            return Err(x_ide_text::t!("key 的长度应为 {1} 到 {2} 个字符", x_keys::MIN_KEY, x_keys::MAX_KEY));
        }
        if !value.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(x_ide_text::t!("key 里有空格、换行或中文，请检查是不是多复制了内容").into());
        }
        Ok(())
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
            return Err(x_ide_text::t!("请填写新厂商的 API key。").into());
        }
        match Keys::open(group)?.get(&self.id)? {
            Some((key, bound)) if bound == to => Ok((to, Some(key))),
            Some(_) => Err(x_ide_text::t!("凭据绑定的地址不同，请重新设置。").into()),
            None => Err(x_ide_text::t!("请填写这家厂商的 API key。").into()),
        }
    }
}

#[derive(Deserialize)]
struct PlannedHeader {
    name: String,
    value: String,
}

#[derive(Deserialize)]
struct Attachment {
    media: String,
    field: String,
    filename: String,
    text_field: String,
}

#[derive(Deserialize)]
struct Transport {
    attachment: Option<Attachment>,
    headers: Vec<PlannedHeader>,
    url: String,
    format: String,
    body: String,
    audio_pointer: String,
    read_as: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbePlan {
    limit_ms: u64,
    silence_ms: u64,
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

impl Service {
    // The settings strand supplies std.net header templates, never the secret.
    // Restrict the slots independently of the selected protocol and reject an
    // extra or missing credential before sending anything.
    fn headers(&self, plan: &Transport, endpoint: &Url) -> Result<x_transfer::header::HeaderMap> {
        use x_transfer::header::{HeaderMap, HeaderName, HeaderValue};
        let invalid: &str = x_ide_text::t!("接口请求头或凭据引用无效。");
        let mut headers = HeaderMap::new();
        let mut filled = false;
        if plan.headers.len() > 2 || self.key.is_some() != self.vendor.keyed {
            return Err(invalid.into());
        }
        for spec in &plan.headers {
            let name = HeaderName::from_lowercase(spec.name.as_bytes()).map_err(|_| invalid)?;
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
                        return Err(invalid.into());
                    }
                    let key = self.key.as_ref().ok_or(invalid)?;
                    let mut value = HeaderValue::from_str(&format!("{prefix}{}", key.expose()))
                        .map_err(|_| invalid)?;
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
                    HeaderValue::from_str(&spec.value).map_err(|_| invalid)?
                }
                _ => return Err(invalid.into()),
            };
            if headers.insert(name, value).is_some() {
                return Err(invalid.into());
            }
        }
        if filled != self.vendor.keyed {
            return Err(invalid.into());
        }
        Ok(headers)
    }

    fn transfer(
        &self,
        list: bool,
        voice: bool,
        wav: Option<Vec<u8>>,
        timeout: Duration,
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
        .map_err(|_| x_ide_text::t!("无法读取接口请求。"))?;

        let mut target = self.vendor.clone();
        target.url.clone_from(&plan.url);
        let original = Url::parse(&self.vendor.url).map_err(|_| x_ide_text::t!("接口地址无效"))?;
        let endpoint = Url::parse(&target.url).map_err(|_| x_ide_text::t!("接口地址无效"))?;
        if original.origin() != endpoint.origin() || self.vendor.address()? != target.address()? {
            return Err(x_ide_text::t!("请求超出已授权地址。").into());
        }

        let headers = self.headers(&plan, &endpoint)?;
        let payload = match plan.format.as_str() {
            "get" if wav.is_none() => Payload::Get,
            "multipart" => {
                let part = plan.attachment.as_ref().ok_or(x_ide_text::t!("缺少附件格式。"))?;
                Payload::Form {
                    fields: [(part.text_field.clone(), plan.body.clone())].into(),
                    name: part.field.clone(),
                    filename: part.filename.clone(),
                    media: part.media.clone(),
                    data: wav.ok_or(x_ide_text::t!("缺少录音数据。"))?,
                }
            }
            "json" => {
                let mut body: Value =
                    serde_json::from_str(&plan.body).map_err(|_| x_ide_text::t!("请求格式错误。"))?;
                if !plan.audio_pointer.is_empty() {
                    let part = plan.attachment.as_ref().ok_or(x_ide_text::t!("缺少附件格式。"))?;
                    let field = body
                        .pointer_mut(&plan.audio_pointer)
                        .ok_or(x_ide_text::t!("缺少音频位置。"))?;
                    *field = Value::String(format!(
                        "data:{};base64,{}",
                        part.media,
                        BASE64_STANDARD.encode(wav.ok_or(x_ide_text::t!("缺少录音数据。"))?)
                    ));
                }
                Payload::Binary {
                    data: serde_json::to_vec(&body).map_err(|_| x_ide_text::t!("请求编码失败。"))?,
                    media: "application/json".into(),
                }
            }
            _ => return Err(x_ide_text::t!("不支持的传输格式。").into()),
        };
        let request = Request {
            url: endpoint,
            headers,
            payload,
            read: true,
            max_bytes: 4 * 1024 * 1024,
            connect_timeout: Duration::from_secs(10),
            access: Access::Approved,
        };
        let response = x_transfer::run(request, Instant::now() + timeout, cancel, None)
            .map_err(|error| self.failure(error))?;
        self.parse(&plan, response.body)
    }

    fn failure(&self, error: TransportError) -> String {
        // StatusCode displays only a number and its canonical reason phrase.
        // Never pass raw server text or the request to the settings process.
        let mut status = String::new();
        let kind = match error {
            TransportError::Status(code) => {
                status = code.to_string();
                "status"
            }
            TransportError::Cancelled => "cancelled",
            TransportError::Limit => "limit",
            TransportError::Utf8 => "utf8",
            TransportError::Read => "read",
            TransportError::Incomplete => "incomplete",
            TransportError::Deadline => "deadline",
            TransportError::Address => "address",
            TransportError::PublicOnly => "public_only",
            TransportError::Resolution => "resolution",
            TransportError::Connection => "connection",
            TransportError::Build => "build",
        };
        match self
            .settings
            .call("model_failure", json!({"kind":kind,"status":status}))
        {
            Ok(Value::String(message)) if !message.is_empty() => message,
            _ => x_ide_text::t!("传输失败，无法读取错误说明。").into(),
        }
    }

    fn parse(&self, plan: &Transport, data: String) -> Result<Value> {
        if self
            .key
            .as_ref()
            .is_some_and(|key| data.contains(key.expose()))
        {
            return Err(x_ide_text::t!("服务意外返回了凭据，已丢弃响应。").into());
        }
        let reply = self
            .settings
            .call("parse_reply", json!({"kind":plan.read_as,"data":data}))?;
        if let Some(reason) = reply["err"].as_str() {
            return Err(reason.into());
        }
        let raw = reply["ok"].as_str().ok_or(x_ide_text::t!("无法读取服务响应。"))?;
        if self
            .key
            .as_ref()
            .is_some_and(|key| raw.contains(key.expose()))
        {
            return Err(x_ide_text::t!("服务意外返回了凭据，已丢弃响应。").into());
        }
        serde_json::from_str(raw).map_err(|_| x_ide_text::t!("无法解码服务响应。").into())
    }
    pub fn probe(&self, list: bool, voice: bool, cancel: oneshot::Receiver<()>) -> Result<Value> {
        let invalid = x_ide_text::t!("模型试用方案无效。");
        let plan: ProbePlan = serde_json::from_value(
            self.settings
                .call("probe_plan", json!({"list":list,"voice":voice}))?,
        )
        .map_err(|_| invalid)?;
        // The original request, not the returned plan, authorizes audio.
        if !(1..=90_000).contains(&plan.limit_ms)
            || plan.silence_ms > 1_000
            || (plan.silence_ms != 0) != (voice && !list)
        {
            return Err(invalid.into());
        }
        let wav = match plan.silence_ms {
            0 => None,
            ms => Some(x_capture::Clip::silence(ms)?.wav()?),
        };
        self.transfer(
            list,
            voice,
            wav,
            Duration::from_millis(plan.limit_ms),
            cancel,
        )
    }
    pub fn transcribe(
        &self,
        wav: Vec<u8>,
        cancel: oneshot::Receiver<()>,
        timeout: Duration,
    ) -> Result<String> {
        let response = self.transfer(false, true, Some(wav), timeout, cancel)?;
        Ok(response["text"]
            .as_str()
            .ok_or(x_ide_text::t!("缺少转写结果。"))?
            .to_owned())
    }
}
