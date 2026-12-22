//! 设置：用哪个大模型，用哪个语音识别。key 不在这里，存在系统的凭据管理器里，这里只记名字。

use std::{fs, path::PathBuf};

use serde::{Deserialize, Serialize};
use x_keys::{Keys, Secret};

/// 大模型接口的格式。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Anthropic,
    OpenAi,
}

/// 一个要联网用的服务。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Service {
    pub kind: Kind,
    pub url: String,
    pub model: String,
    /// key 的名字。本机的服务可以没有。
    pub key: Option<String>,
    /// 想得多深：low、medium、high、xhigh、max。只有 Anthropic 用。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<Service>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<Service>,
}

/// IDE 的目录，放设置、应用的源码和编译结果。测试时用环境变量 `XIDE_HOME` 换到别处。
pub fn home() -> PathBuf {
    if let Some(dir) = std::env::var_os("XIDE_HOME") {
        return dir.into();
    }
    std::env::home_dir().unwrap_or_default().join("xloom")
}

/// key 放在哪一组。测试用别的组，不碰用户自己的 key。
pub fn group() -> String {
    std::env::var("XIDE_KEY_GROUP").unwrap_or_else(|_| x_keys::DEFAULT.into())
}

fn file() -> PathBuf {
    home().join("settings.json")
}

impl Settings {
    /// 每次用的时候再读：用户刚在终端里改过，不用重新打开窗口。
    pub fn load() -> Result<Self, String> {
        let path = file();
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|e| format!("设置文件 {} 有误：{e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("读不出设置文件 {}：{e}", path.display())),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = file();
        let text = serde_json::to_string_pretty(self).expect("设置都能写成 JSON");
        fs::create_dir_all(home())
            .and_then(|()| fs::write(&path, text))
            .map_err(|e| format!("写不了设置文件 {}：{e}", path.display()))
    }
}

/// 网址里的 `主机:端口`。只有本机的服务可以不加密。
pub fn address(url: &str) -> Result<(String, bool), String> {
    let parsed = reqwest::Url::parse(url).map_err(|_| format!("`{url}` 不是网址"))?;
    let host = parsed.host_str().ok_or_else(|| format!("`{url}` 里没有主机名"))?;
    let port = parsed.port_or_known_default().unwrap_or(443);
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    match parsed.scheme() {
        "https" => {}
        "http" if local => {}
        "http" => return Err(format!("`{url}` 不加密，key 会被别人看到，请用 https")),
        _ => return Err(format!("`{url}` 应以 https:// 开头")),
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.query().is_some() {
        return Err("网址里不要带用户名、密码和 `?` 后面的内容".into());
    }
    Ok((format!("{host}:{port}"), local))
}

impl Service {
    /// 取出 key。key 只能发给存它时写的地址，地址对不上就不给。
    pub fn secret(&self) -> Result<Option<Secret>, String> {
        let Some(name) = &self.key else { return Ok(None) };
        let (to, _) = address(&self.url)?;
        match Keys::open(&group())?.get(name)? {
            Some((secret, bound)) if bound == to => Ok(Some(secret)),
            Some((_, bound)) => {
                Err(format!("名叫 {name} 的 key 只能发给 {bound}，设置里的地址是 {to}"))
            }
            None => Err(format!("没有找到名叫 {name} 的 key")),
        }
    }
}
