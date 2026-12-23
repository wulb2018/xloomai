//! 设置：有哪些厂商，每家用哪些模型，现在用的是哪个。key 不在这里，存在系统的凭据管理器里。

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use x_keys::{Keys, Secret};

/// 大模型接口的格式。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Anthropic,
    OpenAi,
}

/// 语音识别用哪种接口。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hears {
    /// OpenAI 的转写接口，上传一个声音文件。
    File,
    /// 声音放在一句对话里发过去，阿里云是这样。
    Chat,
}

/// 现成的厂商：地址不用用户自己填。
#[derive(Debug, Serialize)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    /// 一句话，帮用户认出它。
    pub about: &'static str,
    pub kind: Kind,
    pub url: &'static str,
    /// 在哪个网页上拿 key。本机的服务是空的。
    pub page: &'static str,
    pub chat: bool,
    pub voice: bool,
    /// 常用的模型，排在服务给的列表前面。有的服务不列出语音模型。
    pub models: &'static [&'static str],
    pub voices: &'static [&'static str],
    #[serde(skip)]
    pub hears: Hears,
    /// 一次最多识别几秒，再长服务不收。
    #[serde(skip)]
    pub seconds: u64,
}

/// 一次最多录多久，和 `x_mic` 的上限一样。
const LONGEST: u64 = 300;

const PLAIN: Preset = Preset {
    id: "",
    name: "",
    about: "",
    kind: Kind::OpenAi,
    url: "",
    page: "",
    chat: true,
    voice: false,
    models: &[],
    voices: &[],
    hears: Hears::File,
    seconds: LONGEST,
};

pub const PRESETS: [Preset; 11] = [
    Preset {
        id: "deepseek",
        name: "DeepSeek",
        about: "深度求索",
        url: "https://api.deepseek.com",
        page: "https://platform.deepseek.com/api_keys",
        models: &["deepseek-flash"],
        ..PLAIN
    },
    Preset {
        id: "zhipu",
        name: "智谱",
        about: "GLM",
        url: "https://open.bigmodel.cn/api/paas/v4",
        page: "https://bigmodel.cn/usercenter/proj-mgmt/apikeys",
        voice: true,
        voices: &["glm-asr-2512"],
        seconds: 30,
        ..PLAIN
    },
    Preset {
        id: "kimi",
        name: "Kimi",
        about: "月之暗面",
        url: "https://api.moonshot.cn/v1",
        page: "https://platform.kimi.com/console/api-keys",
        ..PLAIN
    },
    Preset {
        id: "aliyun",
        name: "阿里云百炼",
        about: "通义千问",
        url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        page: "https://bailian.console.aliyun.com/cn-beijing/model/settings/api-key",
        voice: true,
        voices: &["qwen3-asr-flash"],
        hears: Hears::Chat,
        // 它只收 10 MB，声音变成文字以后要大三分之一。
        seconds: 230,
        ..PLAIN
    },
    Preset {
        id: "volcano",
        name: "火山方舟",
        about: "豆包",
        url: "https://ark.cn-beijing.volces.com/api/v3",
        page: "https://console.volcengine.com/ark/region:cn-beijing/apikey",
        ..PLAIN
    },
    Preset {
        id: "siliconflow",
        name: "硅基流动",
        about: "很多家的模型",
        url: "https://api.siliconflow.cn/v1",
        page: "https://cloud.siliconflow.cn/account/ak",
        voice: true,
        voices: &["FunAudioLLM/SenseVoiceSmall", "TeleAI/TeleSpeechASR"],
        ..PLAIN
    },
    Preset {
        id: "claude",
        name: "Claude",
        about: "Anthropic",
        kind: Kind::Anthropic,
        url: "https://api.anthropic.com",
        page: "https://platform.claude.com/settings/keys",
        models: &["claude-opus-5-6"],
        ..PLAIN
    },
    Preset {
        id: "openai",
        name: "OpenAI",
        about: "GPT",
        url: "https://api.openai.com/v1",
        page: "https://platform.openai.com/api-keys",
        voice: true,
        ..PLAIN
    },
    Preset {
        id: "openrouter",
        name: "OpenRouter",
        about: "很多家的模型",
        url: "https://openrouter.ai/api/v1",
        page: "https://openrouter.ai/settings/keys",
        ..PLAIN
    },
    Preset {
        id: "groq",
        name: "Groq",
        about: "语音识别很快",
        url: "https://api.groq.com/openai/v1",
        page: "https://console.groq.com/keys",
        voice: true,
        ..PLAIN
    },
    Preset {
        id: "ollama",
        name: "Ollama",
        about: "模型在这台电脑上，不用 key",
        url: "http://localhost:11434/v1",
        ..PLAIN
    },
];

/// 用户加的一家厂商。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vendor {
    pub id: String,
    /// 用的是哪个现成的厂商。自己填地址的没有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub name: String,
    pub kind: Kind,
    pub url: String,
    /// 要不要 key。只有本机的服务可以不要。
    pub key: bool,
    /// 想得多深：low、medium、high、xhigh、max。只有 Anthropic 用。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default)]
    pub models: Vec<String>,
    /// 语音识别的模型。
    #[serde(default)]
    pub voices: Vec<String>,
}

/// 现在用的是哪一家的哪个模型。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chosen {
    pub vendor: String,
    pub model: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub vendors: Vec<Vendor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<Chosen>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<Chosen>,
}

/// 一个能直接用的模型。
#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    pub kind: Kind,
    pub url: String,
    pub model: String,
    /// key 的名字。本机的服务可以没有。
    pub key: Option<String>,
    pub effort: Option<String>,
}

/// 一个能直接用的语音识别。
#[derive(Clone, Debug, PartialEq)]
pub struct Listener {
    pub service: Service,
    pub hears: Hears,
    pub longest: Duration,
}

/// 做出来的软件、它们的数据、和用户的对话都在这里。测试时用环境变量 `XIDE_HOME` 换到别处。
pub fn home() -> PathBuf {
    given_home().unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join("xloom"))
}

/// 设置、技能和外面的工具放在这里，和 `.claude`、`.codex` 这些在同一个地方。
pub fn config() -> PathBuf {
    given_home().unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(".xloom"))
}

fn given_home() -> Option<PathBuf> {
    std::env::var_os("XIDE_HOME").map(PathBuf::from)
}

/// key 放在哪一组。测试用别的组，不碰用户自己的 key。
pub fn group() -> String {
    std::env::var("XIDE_KEY_GROUP").unwrap_or_else(|_| x_keys::DEFAULT.into())
}

pub fn file() -> PathBuf {
    config().join("settings.json")
}

/// 先写在旁边再换过去，中途断电也不会留下半个文件。
pub fn write(path: &Path, text: &str) -> Result<(), String> {
    let near = path.with_extension("writing");
    fs::create_dir_all(config())
        .and_then(|()| fs::write(&near, text))
        .and_then(|()| fs::rename(&near, path))
        .map_err(|e| format!("写不了 {}：{e}", path.display()))
}

impl Settings {
    /// 每次用的时候再读：设置的窗口可能刚改过，也可能是在别的软件里改的。
    pub fn load() -> Result<Self, String> {
        let path = file();
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}'))
                .map_err(|e| format!("设置文件 {} 有误：{e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("读不出设置文件 {}：{e}", path.display())),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        write(&file(), &serde_json::to_string_pretty(self).expect("设置都能写成 JSON"))
    }

    pub fn vendor(&self, id: &str) -> Option<&Vendor> {
        self.vendors.iter().find(|v| v.id == id)
    }

    /// 现在写应用用的大模型。
    pub fn chat(&self) -> Option<Service> {
        let now = self.model.as_ref()?;
        Some(self.vendor(&now.vendor)?.service(&now.model))
    }

    /// 现在用的语音识别。
    pub fn listener(&self) -> Option<Listener> {
        let now = self.voice.as_ref()?;
        Some(self.vendor(&now.vendor)?.listener(&now.model))
    }

    /// 新加一家时用的编号：`deepseek`、`deepseek-2`……
    pub fn free_id(&self, base: &str) -> String {
        let mut names = std::iter::once(base.to_string()).chain((2..).map(|n| format!("{base}-{n}")));
        names.find(|n| self.vendor(n).is_none()).expect("总有一个没用过")
    }
}

impl Vendor {
    pub fn preset(&self) -> Option<&'static Preset> {
        preset(self.from.as_deref()?)
    }

    /// 它的 key 在凭据管理器里叫什么。
    pub fn key_name(&self) -> String {
        format!("vendor-{}", self.id)
    }

    pub fn service(&self, model: &str) -> Service {
        Service {
            kind: self.kind,
            url: self.url.clone(),
            model: model.into(),
            key: self.key.then(|| self.key_name()),
            effort: self.effort.clone(),
        }
    }

    pub fn listener(&self, model: &str) -> Listener {
        // 地址改过的，就不一定是原来那家了。
        let preset = self.preset().filter(|p| p.url == self.url).unwrap_or(&PLAIN);
        Listener {
            service: self.service(model),
            hears: preset.hears,
            longest: Duration::from_secs(preset.seconds),
        }
    }
}

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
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
            Some((_, bound)) => Err(format!("存着的 key 只能发给 {bound}，设置里的地址是 {to}")),
            None => Err("还没有填 key".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_usable() {
        let mut settings = Settings::default();
        for p in &PRESETS {
            let (_, local) = address(p.url).unwrap();
            assert_eq!(local, p.page.is_empty(), "{}", p.id);
            assert!(!p.url.ends_with('/') && p.chat, "{}", p.id);
            assert!(p.voice || p.voices.is_empty(), "{}", p.id);
            let id = settings.free_id(p.id);
            assert_eq!(id, p.id);
            let vendor = Vendor {
                id,
                from: Some(p.id.into()),
                name: p.name.into(),
                kind: p.kind,
                url: p.url.into(),
                key: !local,
                effort: None,
                models: vec!["m".into()],
                voices: Vec::new(),
            };
            x_keys::check(&vendor.key_name(), "a.com").unwrap();
            settings.vendors.push(vendor);
        }
        assert_eq!(settings.free_id("kimi"), "kimi-2");
        assert_eq!(settings.chat(), None);
        settings.model = Some(Chosen { vendor: "kimi".into(), model: "k".into() });
        settings.voice = Some(Chosen { vendor: "aliyun".into(), model: "q".into() });
        assert_eq!(settings.chat().unwrap().key.as_deref(), Some("vendor-kimi"));
        assert_eq!(settings.listener().unwrap().hears, Hears::Chat);
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
        // 换了地址，就按平常的接口来。
        settings.vendors[3].url = "https://a.com/v1".into();
        assert_eq!(settings.listener().unwrap().hears, Hears::File);
        assert_eq!(address("https://a.com/v1").unwrap(), ("a.com:443".into(), false));
        for bad in ["http://a.com", "ftp://a.com", "https://a:b@c.com", "https://a.com/?k=1", "a"] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }
}
