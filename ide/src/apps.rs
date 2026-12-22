//! 应用的源码。每个应用一个目录，大模型只能读写其中的源文件。

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    process::{command, run, Output},
    settings::home,
};

/// 一个文件最多多大。
const MAX_FILE: usize = 512 * 1024;
/// 能读写哪些文件，和 `std.project` 一样（spec/project.md）。
const KINDS: [&str; 4] = [".x", ".md", ".txt", ".json"];

/// 关掉窗口以后还要记得的。
#[derive(Default, Serialize, Deserialize)]
pub struct State {
    /// 正在做哪个应用。
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default)]
    pub apps: BTreeMap<String, Memory>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Memory {
    /// 用户同意过的权限。放在应用的目录外面，大模型改不了。
    #[serde(default)]
    pub allowed: Vec<String>,
    /// 用户最近提过的要求，重新开始对话时告诉大模型。
    #[serde(default)]
    pub asked: Vec<String>,
}

impl State {
    pub fn load() -> Self {
        // 读不出来就当没有：最多再问用户一遍。
        let text = fs::read_to_string(home().join("state.json")).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = home().join("state.json");
        let text = serde_json::to_string_pretty(self).expect("都能写成 JSON");
        fs::create_dir_all(home())
            .and_then(|()| fs::write(&path, text))
            .map_err(|e| format!("写不了 {}：{e}", path.display()))
    }
}

/// 已有的应用。
pub fn all() -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(home().join("apps"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("x.pack").is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| App::check_name(n).is_ok())
        .collect();
    names.sort();
    names
}

pub struct App {
    pub name: String,
    root: PathBuf,
}

impl App {
    fn check_name(name: &str) -> Result<(), String> {
        let good = name.len() <= 40
            && name.starts_with(|c: char| c.is_ascii_lowercase())
            && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if good && !is_device(name) {
            Ok(())
        } else {
            Err("应用的名字用小写字母开头，只含小写字母、数字和下划线".into())
        }
    }

    pub fn open(name: &str) -> Result<Self, String> {
        Self::check_name(name)?;
        let root = home().join("apps").join(name);
        if !root.is_dir() {
            return Err(format!("没有名叫 {name} 的应用"));
        }
        Ok(Self { name: name.into(), root })
    }

    pub fn create(name: &str) -> Result<Self, String> {
        Self::check_name(name)?;
        let root = home().join("apps").join(name);
        if root.exists() {
            return Err(format!("已经有名叫 {name} 的应用，换个名字，或者打开它接着做"));
        }
        fs::create_dir_all(&root).map_err(|e| format!("建不了目录 {}：{e}", root.display()))?;
        Ok(Self { name: name.into(), root })
    }

    /// 应用里的路径换成磁盘上的。只收项目里的源文件，不能跑到外面去。
    fn path(&self, path: &str) -> Result<PathBuf, String> {
        let parts: Vec<&str> = path.split('/').collect();
        let good = |p: &&str| {
            !p.is_empty()
                && !p.starts_with('.')
                && !p.ends_with('.')
                && p.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
                && !is_device(p)
        };
        if !parts.iter().all(good) || parts.len() > 6 || path.len() > 200 {
            return Err(format!(
                "`{path}` 不行：写相对于应用目录的路径，用 `/` 分隔，只含字母、数字、`_`、`-`、`.`"
            ));
        }
        if path != "x.pack" && !KINDS.iter().any(|k| path.ends_with(k)) {
            return Err(format!("`{path}` 不行：只能读写 x.pack 和 {} 文件", KINDS.join("、")));
        }
        Ok(self.root.join(parts.iter().collect::<PathBuf>()))
    }

    /// 所有源文件，路径和大小。
    pub fn files(&self) -> Vec<(String, u64)> {
        fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, u64)>) {
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                let Ok(name) = e.file_name().into_string() else { continue };
                let Ok(kind) = e.file_type() else { continue };
                let path = format!("{prefix}{name}");
                if kind.is_dir() && name != "build" && !name.starts_with('.') {
                    walk(&e.path(), &format!("{path}/"), out);
                } else if kind.is_file()
                    && (path == "x.pack" || KINDS.iter().any(|k| name.ends_with(k)))
                {
                    out.push((path, e.metadata().map_or(0, |m| m.len())));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, "", &mut out);
        out.sort();
        out
    }

    pub fn read(&self, path: &str) -> Result<String, String> {
        fs::read_to_string(self.path(path)?).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("没有 {path}"),
            _ => format!("读不了 {path}：{e}"),
        })
    }

    pub fn write(&self, path: &str, text: &str) -> Result<(), String> {
        let to = self.path(path)?;
        if text.len() > MAX_FILE {
            return Err(format!("{path} 太大，拆成几个文件"));
        }
        let failed = |e| format!("写不了 {path}：{e}");
        fs::create_dir_all(to.parent().expect("在应用目录里")).map_err(failed)?;
        // 先写到旁边再换过去，中途出错也不会留下半个文件。
        let near = to.with_extension("writing");
        fs::write(&near, text).and_then(|()| fs::rename(&near, &to)).map_err(failed)
    }

    /// 把 `old` 换成 `new`。`old` 只能出现一次，否则不知道要改哪一处。
    pub fn edit(&self, path: &str, old: &str, new: &str) -> Result<(), String> {
        // 文件可能是用户在 Windows 上改过的，换行不一样。
        let text = self.read(path)?.replace("\r\n", "\n");
        if old.is_empty() {
            return Err("old 不能是空的".into());
        }
        match text.matches(old).count() {
            1 => self.write(path, &text.replacen(old, new, 1)),
            0 => Err(format!("{path} 里没有这段 old，先读一遍再改")),
            n => Err(format!("这段 old 在 {path} 里出现了 {n} 次，多带几行，让它只有一处")),
        }
    }

    pub fn delete(&self, path: &str) -> Result<(), String> {
        let at = self.path(path)?;
        if !at.is_file() {
            return Err(format!("没有 {path}"));
        }
        fs::remove_file(at).map_err(|e| format!("删不了 {path}：{e}"))
    }

    async fn x(&self, args: &[&str], limit: u64) -> Result<Output, String> {
        let mut c = command("x");
        // 在应用的目录里运行，诊断里的路径就是大模型写的那个。
        c.args(args).current_dir(&self.root);
        run("x", c, Duration::from_secs(limit)).await
    }

    /// 检查。`Ok` 里是警告，`Err` 里是要改的错误。
    pub async fn check(&self) -> Result<String, String> {
        let done = self.x(&["check", ".", "--json"], 60).await?;
        let found = problems(&done.out);
        if done.ok {
            Ok(found)
        } else {
            Err(or_tail(found, &done))
        }
    }

    pub async fn test(&self) -> Result<String, String> {
        let done = self.x(&["test", ".", "--json"], 300).await?;
        let (mut passed, mut failed) = (0, String::new());
        for v in lines(&done.out) {
            match v["status"].as_str() {
                Some("pass") => passed += 1,
                Some(_) => failed.push_str(&format!(
                    "{}:{} {}\n{}\n",
                    v["file"].as_str().unwrap_or(""),
                    v["line"],
                    v["test"].as_str().unwrap_or(""),
                    v["text"].as_str().unwrap_or(""),
                )),
                None => {}
            }
            if let Some(path) = v["snapshot"].as_str() {
                let text = v["text"].as_str().unwrap_or("");
                failed.push_str(&format!("{path} 和现在的工具说明不同：{text}\n"));
            }
        }
        if done.ok {
            return Ok(format!("{passed} 个测试都通过"));
        }
        let mut text = problems(&done.out);
        text.push_str(&failed);
        Err(format!("{}\n（通过了 {passed} 个）", or_tail(text, &done)))
    }

    /// 编译到一个新目录，不碰正在运行的版本。
    pub async fn build(&self) -> Result<Vec<Image>, String> {
        let parent = home().join("build").join(&self.name);
        let mut old: Vec<u32> = fs::read_dir(&parent)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect();
        old.sort();
        let next = old.last().map_or(1, |n| n + 1);
        // 留最近三次，更早的不会再用。正在运行的删不掉，下次再删。
        for n in old.iter().rev().skip(3) {
            let _ = fs::remove_dir_all(parent.join(n.to_string()));
        }
        let out = parent.join(next.to_string());
        let dir = out.to_str().ok_or("应用的目录名有不能用的字符")?;
        let done = self.x(&["build", ".", "--offline", "--json", "--out", dir], 300).await?;
        let mut images = Vec::new();
        for v in lines(&done.out) {
            if let Some(why) = v["message"].as_str().filter(|_| v["failed"].is_string()) {
                return Err(format!("编译失败：{why}"));
            }
            if v["image"].is_string() {
                images.push(serde_json::from_value(v).map_err(|e| format!("x build：{e}"))?);
            }
        }
        if !done.ok || images.is_empty() {
            return Err(or_tail(problems(&done.out), &done));
        }
        Ok(images)
    }
}

/// `x build --json` 的一行。
#[derive(Clone, Debug, Deserialize)]
pub struct Image {
    /// 线的全名。
    #[serde(rename = "image")]
    pub strand: String,
    pub path: PathBuf,
    pub net: Vec<String>,
    pub keys: Vec<String>,
    pub listen: Vec<String>,
}

/// Windows 把这些名字当成设备，带后缀也一样，例如 `con.x`。
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().to_ascii_lowercase();
    let port = stem.strip_prefix("com").or_else(|| stem.strip_prefix("lpt"));
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || port.is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
}

fn lines(out: &str) -> impl Iterator<Item = Value> + '_ {
    out.lines().filter_map(|l| serde_json::from_str(l).ok())
}

/// 诊断写成大模型好读的样子。错误多时只给前面的，改完再看后面的。
fn problems(out: &str) -> String {
    const MAX: usize = 30;
    let mut text = String::new();
    let mut n = 0;
    for v in lines(out).filter(|v| v["code"].is_string()) {
        n += 1;
        if n > MAX {
            continue;
        }
        let get = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let word = if v["severity"] == "warning" { "警告" } else { "错误" };
        text.push_str(&format!(
            "{}:{}:{} {word} {} {}\n",
            get("file"),
            v["line"],
            v["col"],
            get("code"),
            get("message"),
        ));
        if !get("hint").is_empty() {
            text.push_str(&format!("  提示：{}\n", get("hint")));
        }
    }
    if n > MAX {
        text.push_str(&format!("（还有 {} 个，先改这些）\n", n - MAX));
    }
    text
}

/// 没有读到原因时，给出标准错误的最后几行。
fn or_tail(text: String, done: &Output) -> String {
    if !text.is_empty() {
        return text;
    }
    let lines: Vec<&str> = done.err.lines().collect();
    lines[lines.len().saturating_sub(20)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App { name: "a".into(), root: PathBuf::from("root") }
    }

    #[test]
    fn paths_stay_inside() {
        for good in ["x.pack", "main.x", "web/page.x", "notes.md", "common.x", "console.x"] {
            assert!(app().path(good).is_ok(), "{good}");
        }
        for bad in [
            "", "../a.x", "/a.x", "C:/a.x", "a\\b.x", "web/../../a.x", ".git/a.x", "a.exe", "a.x ",
            "web//a.x", "con:.x", "sub/x.pack", "a.x/", "con.x", "NUL.txt", "com1/a.x",
        ] {
            assert!(app().path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names() {
        assert!(App::check_name("todo_2").is_ok());
        for bad in ["", "Todo", "2a", "a-b", "a/b", "..", "记账", "nul"] {
            assert!(App::check_name(bad).is_err(), "{bad}");
        }
    }
}
