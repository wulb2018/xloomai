//! 对话存在磁盘上：IDE 做好的软件打开以后，里面的智能体接着同一个对话说；关掉再开也一样。

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    time::{Duration, SystemTime},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    model::{Chat, Tool},
    settings::{home, Kind, Service},
};

/// IDE 自己的对话。应用的名字不会用下划线开头，所以不会重。
pub(super) const IDE: &str = "_ide";

/// 很长的对话接着说很贵。刚说完不久的除外：用户多半是接着上一句。
const LONG: i64 = 100_000;
const RECENT: Duration = Duration::from_secs(3600);

#[derive(Serialize, Deserialize)]
struct Saved {
    /// 手册、工具和模型的指纹。变了就不能原样接着说。
    key: u64,
    tokens: i64,
    /// 用户最后说的那句，给他看接上了哪一次。
    asked: String,
    messages: Value,
}

fn file(owner: &str) -> PathBuf {
    home().join("memory").join(format!("{owner}.chat.json"))
}

fn key(service: &Service, system: &str, tools: &[Tool]) -> u64 {
    let mut h = DefaultHasher::new();
    // 地址不算：万一真的接不上，会换一个新的对话重来。
    (service.kind == Kind::Anthropic, &service.model, system).hash(&mut h);
    for t in tools {
        (t.name, t.about, t.input.to_string()).hash(&mut h);
    }
    h.finish()
}

pub(super) fn save(
    owner: &str,
    chat: &Chat,
    (service, system, tools): (&Service, &str, &[Tool]),
    tokens: i64,
    asked: &str,
) {
    let key = key(service, system, tools);
    let saved = Saved { key, tokens, asked: asked.into(), messages: chat.messages() };
    let text = serde_json::to_string(&saved).expect("都能写成 JSON");
    // 存不下最多是下次从头说起，不打断用户。先写旁边再换过去，不留半个文件。
    let near = file(owner).with_extension("writing");
    let _ = fs::create_dir_all(home().join("memory"))
        .and_then(|()| fs::write(&near, text))
        .and_then(|()| fs::rename(&near, file(owner)));
}

/// 接着说：把存下来的放进新开的对话，返回它有多长、用户最后说的那句。
/// `any` 为真时不管多长多久以前的都接。
pub(super) fn restore(
    owner: &str,
    chat: &mut Chat,
    (service, system, tools): (&Service, &str, &[Tool]),
    any: bool,
) -> Option<(i64, String)> {
    let path = file(owner);
    let saved: Saved = serde_json::from_str(&fs::read_to_string(&path).ok()?).ok()?;
    let age = SystemTime::now().duration_since(fs::metadata(&path).ok()?.modified().ok()?);
    let recent = age.unwrap_or_default() < RECENT;
    let same = saved.key == key(service, system, tools);
    if !same || !(any || recent || saved.tokens <= LONG) {
        return None;
    }
    chat.restore(saved.messages);
    Some((saved.tokens, saved.asked))
}

pub(super) fn forget(owner: &str) {
    let _ = fs::remove_file(file(owner));
}
