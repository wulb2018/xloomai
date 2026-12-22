//! 应用的界面：`ui/` 里的 HTML、CSS、JS，和窗口的样子。
//!
//! 界面只管显示和输入，逻辑和数据都在 X 里。这一条由这里检查，不靠提示词。

use std::{collections::BTreeMap, sync::Arc};

use serde::{Deserialize, Serialize};

/// 窗口的样子，写在 `ui/app.json`。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// 软件的名字，也是 exe 的文件名。
    pub title: String,
    pub width: i32,
    pub height: i32,
    #[serde(default = "yes")]
    pub resizable: bool,
}

fn yes() -> bool {
    true
}

impl Look {
    pub fn read(text: &str) -> Result<Self, String> {
        let look: Self = serde_json::from_str(text).map_err(|e| {
            format!(
                "ui/app.json 不对：{e}。写成 {{\"title\": \"记账本\", \"width\": 360, \
                 \"height\": 560, \"resizable\": true}}"
            )
        })?;
        let bad = |c: char| c.is_control() || "\\/:*?\"<>|".contains(c);
        let title = look.title.trim();
        if title.is_empty() || title.chars().count() > 20 || title.contains(bad) || title.ends_with('.') {
            return Err("title 是 exe 的文件名：1 到 20 个字，不能有 \\ / : * ? \" < > |".into());
        }
        if !(240..=1600).contains(&look.width) || !(200..=1100).contains(&look.height) {
            return Err("窗口的 width 在 240 到 1600 之间，height 在 200 到 1100 之间".into());
        }
        Ok(Self { title: title.into(), ..look })
    }
}

/// 一个版本的界面。
#[derive(Clone)]
pub struct Site {
    pub look: Look,
    pub files: Arc<BTreeMap<String, Vec<u8>>>,
}

/// `ui/` 里能放的文件。
pub const KINDS: [&str; 5] = [".html", ".css", ".js", ".svg", ".json"];

/// 界面里不许用的，和该怎么做。
const BANNED: [(&str, &str); 19] = [
    ("localStorage", KEEP),
    ("sessionStorage", KEEP),
    ("indexedDB", KEEP),
    ("document.cookie", KEEP),
    ("caches.open", KEEP),
    ("fetch(", NET),
    ("XMLHttpRequest", NET),
    ("WebSocket", NET),
    ("EventSource", NET),
    ("sendBeacon", NET),
    ("RTCPeerConnection", NET),
    ("eval(", CODE),
    ("new Function", CODE),
    ("WebAssembly", CODE),
    ("importScripts", CODE),
    ("alert(", ASK),
    ("confirm(", ASK),
    ("prompt(", ASK),
    ("<iframe", "不能嵌别的网页"),
];
const KEEP: &str = "界面不存数据。数据放在 X 的 keep 里，用 x.call 取和改";
const NET: &str = "界面不联网。联网写在 X 里，再用 x.call 调用";
const CODE: &str = "界面不运行拼出来的代码，逻辑写在 X 里";
const ASK: &str = "不用系统的对话框，在页面里显示提示和确认";

/// 界面文件有没有做不该它做的事。返回要改的地方。
pub fn check(path: &str, text: &str) -> Vec<String> {
    if path == "ui/app.json" {
        return Look::read(text).err().into_iter().collect();
    }
    if !path.ends_with(".html") && !path.ends_with(".js") && !path.ends_with(".css") {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (n, line) in text.lines().enumerate() {
        for (what, why) in BANNED {
            if line.match_indices(what).any(|(at, _)| stands_alone(&line[..at], what)) {
                found.push(format!("{path}:{} 用了 `{what}`：{why}", n + 1));
            }
        }
        // 外面的脚本、字体和图片：没有网就坏，也等于让别人的代码进来。
        let low = line.to_ascii_lowercase();
        let outside = ["src=\"http", "src='http", "src=\"//", "@import", "url(http", "url(\"http", "url('http"];
        let link = low.contains("<link") && low.contains("http");
        if link || outside.iter().any(|o| low.contains(o)) {
            found.push(format!("{path}:{} 引用了外面的文件：都要写在 ui/ 里", n + 1));
        }
    }
    found.truncate(20);
    found
}

/// `showAlert(` 里也有 `alert(`，前面连着别的字母就不是它。`window.alert(` 算。
fn stands_alone(before: &str, what: &str) -> bool {
    if !what.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return true;
    }
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    if before.ends_with(part) {
        return false;
    }
    match before.strip_suffix('.') {
        Some(owner) => ["window", "self", "globalThis", "navigator"].iter().any(|w| owner.ends_with(w)),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks() {
        let good = Look::read(r#"{"title": " 记账本 ", "width": 360, "height": 560}"#).unwrap();
        assert_eq!((good.title.as_str(), good.resizable), ("记账本", true));
        for bad in [
            r#"{"title": "a/b", "width": 360, "height": 560}"#,
            r#"{"title": "", "width": 360, "height": 560}"#,
            r#"{"title": "a", "width": 36, "height": 560}"#,
            r#"{"title": "a", "width": 360, "height": 560, "icon": "x"}"#,
        ] {
            assert!(Look::read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_shows() {
        let bad = |line: &str| !check("ui/a.js", line).is_empty();
        for line in [
            "localStorage.setItem('a', 1)",
            "await fetch('/a')",
            "window.alert('x')",
            "if (confirm('删掉？')) go()",
            "<script src=\"https://cdn.example.com/a.js\"></script>",
            "new WebSocket(u)",
        ] {
            assert!(bad(line), "{line}");
        }
        for line in [
            "showAlert('x')",
            "await x.call('add', {amount: 5})",
            "list.prompt(1)",
            "<a href=\"https://example.com\">官网</a>",
            "function refetch() {}",
        ] {
            assert!(!bad(line), "{line}");
        }
        assert!(check("ui/a.svg", "xmlns=\"http://www.w3.org/2000/svg\"").is_empty());
    }
}
