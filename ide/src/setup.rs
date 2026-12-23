//! 设置窗口和“填 key”的窗口要做的事。窗口只管显示，在 `src/win/setup/`。
//!
//! key 一收到就存进系统的凭据管理器，不写进文件，不再给回窗口，也不给大模型看。

use std::{sync::Arc, time::Duration};

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::timeout;
use x_keys::{Keys, Secret};

use crate::{
    model::{self, Chat, Input},
    settings::{address, file, group, preset, Chosen, Kind, Settings, Vendor, PRESETS},
    site::{Look, Site},
    voice,
};

const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// 软件或者外面的工具要用的一个 key，请用户填。
#[derive(Clone, Debug)]
pub struct KeyAsk {
    pub name: String,
    /// 只会发给这里，`主机:端口`。
    pub to: String,
    pub why: String,
}

fn site(title: &str, (width, height): (i32, i32), page: &str, extra: Option<(&str, String)>) -> Site {
    let mut files = [
        ("index.html", page),
        ("setup.css", include_str!("win/setup/setup.css")),
        ("setup.js", include_str!("win/setup/setup.js")),
        ("key.js", include_str!("win/setup/key.js")),
    ]
    .map(|(name, text)| (name.to_string(), text.as_bytes().to_vec()))
    .to_vec();
    files.extend(extra.map(|(name, text)| (name.to_string(), text.into_bytes())));
    let look = Look { title: title.into(), width, height, resizable: true };
    Site { look, files: Arc::new(files.into_iter().collect()) }
}

/// 设置的窗口。
pub fn page() -> Site {
    site("设置", (720, 700), include_str!("win/setup/index.html"), None)
}

/// 填一个 key 的窗口。
pub fn key_page(ask: &KeyAsk) -> Site {
    let ask = json!({"name": ask.name, "to": ask.to.trim_end_matches(":443"), "why": ask.why});
    let page = include_str!("win/setup/key.html");
    site("填 key", (480, 330), page, Some(("ask.json", ask.to_string())))
}

/// 窗口请求做的一件事，用到哪几项看是什么事。
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Ask {
    /// 哪一家。
    id: String,
    from: Option<String>,
    name: String,
    kind: Option<Kind>,
    url: String,
    effort: Option<String>,
    key: Option<String>,
    /// 说的是语音识别，不是写应用的大模型。
    voice: bool,
    model: String,
    on: bool,
}

pub async fn answer(what: &str, args: Value) -> Result<Value, String> {
    // 出错的说明里可能带着内容，内容里可能有 key，所以不显示。
    let mut ask: Ask = serde_json::from_value(args).map_err(|_| "窗口发来的内容不对".to_string())?;
    let secret = ask.key.take().map(|k| Secret::new(k.trim().to_string()));
    let mut settings = Settings::load();
    if what == "reset" {
        // 文件写坏了，页面上问过用户：旧的改个名字留着，重新开始。
        if settings.is_err() {
            let _ = std::fs::rename(file(), file().with_extension("broken.json"));
        }
        return Ok(state(&Settings::load()?));
    }
    let settings = settings.as_mut().map_err(|e| e.clone())?;
    match what {
        "state" => {}
        "save" => {
            let id = save(settings, ask, secret)?;
            let mut all = state(settings);
            all["id"] = id.into();
            return Ok(all);
        }
        "forget" => {
            // 先去掉设置再删 key：反过来的话，中间出错会留下一家没有 key 的。
            let vendor = one(settings, &ask.id)?.clone();
            settings.vendors.retain(|v| v.id != ask.id);
            for now in [&mut settings.model, &mut settings.voice] {
                now.take_if(|n| n.vendor == ask.id);
            }
            refill(settings);
            settings.save()?;
            if vendor.key {
                Keys::open(&group())?.remove(&vendor.key_name())?;
            }
        }
        "model" => {
            mark(settings, &ask)?;
            settings.save()?;
        }
        "use" => {
            let vendor = one(settings, &ask.id)?;
            let list = if ask.voice { &vendor.voices } else { &vendor.models };
            if !list.contains(&ask.model) {
                return Err(format!("{} 里没有加 {}", vendor.name, ask.model));
            }
            *now(settings, ask.voice) = Some(Chosen { vendor: ask.id, model: ask.model });
            settings.save()?;
        }
        "list" => {
            let service = one(settings, &ask.id)?.service("");
            let got = timeout(Duration::from_secs(30), model::list(&service)).await;
            return got.map_err(|_| "等了太久，服务没有回答".to_string())?.map(Value::from).map_err(|f| f.why);
        }
        "try" => return attempt(settings, ask.voice).await.map(Value::from),
        _ => return Err(format!("没有 {what} 这件事")),
    }
    Ok(state(settings))
}

/// 存下软件要用的一个 key。
pub fn store(ask: &KeyAsk, args: &Value) -> Result<Value, String> {
    let secret = Secret::new(args["key"].as_str().unwrap_or_default().trim().to_string());
    Keys::open(&group())?.set(&ask.name, &ask.to, &secret)?;
    Ok(Value::Null)
}

fn one<'a>(settings: &'a Settings, id: &str) -> Result<&'a Vendor, String> {
    settings.vendor(id).ok_or_else(|| "这一家已经删掉了，关掉窗口重新打开看看".into())
}

fn now(settings: &mut Settings, voice: bool) -> &mut Option<Chosen> {
    if voice { &mut settings.voice } else { &mut settings.model }
}

/// 从网页上复制的常常是完整的接口地址，后面那一段去掉。
fn tidy(url: &str, kind: Kind) -> &str {
    let mut url = url.trim().trim_end_matches('/');
    for tail in ["/chat/completions", "/audio/transcriptions", "/models", "/messages"] {
        url = url.strip_suffix(tail).unwrap_or(url);
    }
    // Claude 的接口自己会加上这一段。
    if kind == Kind::Anthropic { url.strip_suffix("/v1").unwrap_or(url) } else { url }
}

/// 加一家，或者改已经加了的。返回它的编号。
fn save(settings: &mut Settings, ask: Ask, secret: Option<Secret>) -> Result<String, String> {
    let secret = secret.filter(|s| !s.expose().is_empty());
    let old = settings.vendor(&ask.id).cloned();
    let from = old.as_ref().map_or(ask.from, |v| v.from.clone()).filter(|f| preset(f).is_some());
    let kind = ask.kind.unwrap_or(Kind::OpenAi);
    let url = tidy(&ask.url, kind).to_string();
    if url.is_empty() {
        return Err("还没有填地址".into());
    }
    let (to, local) = address(&url)?;
    if let Some(e) = &ask.effort {
        if !EFFORTS.contains(&e.as_str()) {
            return Err(format!("想得多深只能是 {}", EFFORTS.join("、")));
        }
    }
    let id = old.as_ref().map(|v| v.id.clone());
    let id = id.unwrap_or_else(|| settings.free_id(from.as_deref().unwrap_or("custom")));
    let name = ask.name.trim();
    let host = to.trim_end_matches(":443");
    let mut vendor = Vendor {
        id: id.clone(),
        from,
        name: if name.is_empty() { host.into() } else { name.chars().take(40).collect() },
        kind,
        url,
        key: false,
        effort: ask.effort.filter(|_| kind == Kind::Anthropic),
        models: old.as_ref().map(|v| v.models.clone()).unwrap_or_default(),
        voices: old.as_ref().map(|v| v.voices.clone()).unwrap_or_default(),
    };
    let kept = old.as_ref().filter(|v| v.key);
    vendor.key = match (&secret, kept) {
        (Some(secret), _) => {
            Keys::open(&group())?.set(&vendor.key_name(), &to, secret)?;
            true
        }
        (None, Some(old)) if address(&old.url).is_ok_and(|(was, _)| was == to) => true,
        (None, _) if local => false,
        (None, Some(_)) => return Err("地址换了，key 要重新填一次：它只能发给填它时的那个地址".into()),
        (None, None) => return Err("还没有填 key".into()),
    };
    match settings.vendors.iter_mut().find(|v| v.id == id) {
        Some(at) => *at = vendor,
        None => settings.vendors.push(vendor),
    }
    settings.save()?;
    Ok(id)
}

/// 加上或者去掉一个模型。加的是第一个，就从它用起。
fn mark(settings: &mut Settings, ask: &Ask) -> Result<(), String> {
    let model = ask.model.trim();
    if model.is_empty() || model.chars().count() > 200 || model.chars().any(char::is_control) {
        return Err("模型的名字不对".into());
    }
    one(settings, &ask.id)?;
    let this = Chosen { vendor: ask.id.clone(), model: model.into() };
    let vendor = settings.vendors.iter_mut().find(|v| v.id == ask.id).expect("刚看过");
    let list = if ask.voice { &mut vendor.voices } else { &mut vendor.models };
    list.retain(|m| m != model);
    if ask.on {
        list.push(model.into());
    }
    let now = now(settings, ask.voice);
    if ask.on {
        now.get_or_insert(this);
    } else {
        now.take_if(|n| *n == this);
        refill(settings);
    }
    Ok(())
}

/// 正在用的去掉了，换成剩下的第一个，免得下一句话说没有选。
fn refill(settings: &mut Settings) {
    for voice in [false, true] {
        let one = |v: &Vendor| {
            let model = if voice { v.voices.first() } else { v.models.first() }?;
            Some(Chosen { vendor: v.id.clone(), model: model.clone() })
        };
        let first = settings.vendors.iter().find_map(one);
        let now = now(settings, voice);
        if now.is_none() {
            *now = first;
        }
    }
}

/// 真的问一次，看能不能用。
async fn attempt(settings: &Settings, voice: bool) -> Result<String, String> {
    let wait = Duration::from_secs(60);
    let late = |_| "等了一分钟，没有回答".to_string();
    if voice {
        let listener = settings.listener().ok_or("还没有选语音识别的模型")?;
        // 一秒没有声音的录音，只看它收不收。
        let done = timeout(wait, voice::transcribe(&listener, voice::silence())).await.map_err(late)?;
        return done.map(|_| "能用。点麦克风说一句试试".into()).map_err(|f| f.why);
    }
    let service = settings.chat().ok_or("还没有选大模型")?;
    let mut chat = Chat::new(&service, "用户在试你能不能用。", &[]).map_err(|f| f.why)?;
    chat.add(vec![Input::User("只回答两个字：能用".into())]);
    let reply = timeout(wait, chat.turn(&mut |_| {})).await.map_err(late)?.map_err(|f| f.why)?;
    let said: String = reply.text.trim().chars().take(60).collect();
    Ok(if said.is_empty() { "能用".into() } else { format!("能用，它回答：{said}") })
}

/// 窗口要显示的全部内容。里面没有 key，只说存了没有。
fn state(settings: &Settings) -> Value {
    let vendors = settings.vendors.iter().map(|v| {
        let mut all = serde_json::to_value(v).expect("能写成 JSON");
        let secret = v.service("").secret();
        all["ready"] = secret.is_ok().into();
        all["why"] = secret.err().into();
        all["host"] = address(&v.url).map_or(v.url.clone(), |(to, _)| to.trim_end_matches(":443").into()).into();
        all
    });
    json!({
        "vendors": vendors.collect::<Vec<_>>(),
        "model": settings.model,
        "voice": settings.voice,
        "presets": PRESETS,
        "file": file(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendors_come_and_go() {
        let ask = |id: &str, from: &str, url: &str| Ask {
            id: id.into(),
            from: Some(from.into()),
            url: url.into(),
            ..Ask::default()
        };
        // 不碰磁盘上的设置：下面几个都在写文件以前就停了。
        let mut s = Settings::default();
        for (url, why) in [
            ("", "还没有填地址"),
            ("https://a.com/v1", "还没有填 key"),
            ("http://a.com/v1", "不加密"),
        ] {
            let e = save(&mut s, ask("", "kimi", url), None).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        assert_eq!(tidy(" https://a.com/v1/chat/completions/ ", Kind::OpenAi), "https://a.com/v1");
        assert_eq!(tidy("https://a.com/v1/models", Kind::OpenAi), "https://a.com/v1");
        assert_eq!(tidy("https://a.com/v1/messages", Kind::Anthropic), "https://a.com");

        s.vendors.push(Vendor {
            id: "a".into(),
            from: None,
            name: "甲".into(),
            kind: Kind::OpenAi,
            url: "https://a.com/v1".into(),
            key: true,
            effort: None,
            models: Vec::new(),
            voices: Vec::new(),
        });
        let e = save(&mut s, ask("a", "", "https://b.com/v1"), None).unwrap_err();
        assert!(e.contains("重新填"), "{e}");

        let mut set = |model: &str, voice, on| {
            mark(&mut s, &Ask { id: "a".into(), model: model.into(), voice, on, ..Ask::default() }).unwrap();
            (s.model.clone().map(|m| m.model), s.voice.clone().map(|m| m.model), s.vendors[0].clone())
        };
        set("m1", false, true);
        set("m2", false, true);
        let (model, voice, vendor) = set("v1", true, true);
        assert_eq!((model.as_deref(), voice.as_deref()), (Some("m1"), Some("v1")));
        assert_eq!((vendor.models.len(), vendor.voices.len()), (2, 1));
        let (model, ..) = set("m1", false, false);
        assert_eq!(model.as_deref(), Some("m2"), "去掉正在用的，换成剩下的");
        let (model, _, vendor) = set("m2", false, false);
        assert_eq!((model, vendor.models.len()), (None, 0));
        let bad = Ask { id: "a".into(), model: "a\nb".into(), on: true, ..Ask::default() };
        assert!(mark(&mut s, &bad).is_err());
    }
}
