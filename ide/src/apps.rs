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
    folders::Need,
    payload::Package,
    process::{command, run, Output},
    settings::home,
    site::{self, Look, Site},
};

/// 一个文件最多多大。
const MAX_FILE: usize = 512 * 1024;
/// 能读写哪些文件，和 `std.project` 一样（spec/project.md）。
const KINDS: [&str; 4] = [".x", ".md", ".txt", ".json"];

/// 正在做哪个应用。
#[derive(Default, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub current: Option<String>,
}

/// 一次要求和做完以后说的话。
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Past {
    pub asked: String,
    #[serde(default)]
    pub said: String,
}

/// 关于一个应用要记得的。放在应用的目录外面，应用自己改不了。
/// IDE 和应用是两个程序，所以每个应用一个文件，不会互相盖掉。
#[derive(Default, Serialize, Deserialize)]
pub struct Memory {
    /// 用户同意过的权限。
    #[serde(default)]
    pub allowed: Vec<String>,
    #[serde(default)]
    pub history: Vec<Past>,
}

fn read_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    // 读不出来就当没有：最多再问用户一遍。
    serde_json::from_str(&fs::read_to_string(path).unwrap_or_default()).unwrap_or_default()
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).expect("都能写成 JSON");
    fs::create_dir_all(path.parent().expect("在目录里"))
        .and_then(|()| fs::write(path, text))
        .map_err(|e| format!("写不了 {}：{e}", path.display()))
}

impl State {
    pub fn load() -> Self {
        read_json(&home().join("state.json"))
    }

    pub fn save(&self) -> Result<(), String> {
        write_json(&home().join("state.json"), self)
    }
}

impl Memory {
    fn file(app: &str) -> PathBuf {
        home().join("memory").join(format!("{app}.json"))
    }

    pub fn load(app: &str) -> Self {
        read_json(&Self::file(app))
    }

    pub fn save(&self, app: &str) -> Result<(), String> {
        write_json(&Self::file(app), self)
    }

    /// 记下一次要求。只留最近的，太早的多半已经不对了。
    pub fn add(&mut self, asked: &str, said: &str) {
        let short = |t: &str| t.chars().take(600).collect::<String>();
        let past = Past { asked: short(asked), said: short(said) };
        // 交付时已经记过一次。
        if self.history.last() == Some(&past) {
            return;
        }
        self.history.push(past);
        let extra = self.history.len().saturating_sub(30);
        self.history.drain(..extra);
    }
}

/// 智能体记下的关于用户的事，所有应用共用。
pub struct Notes;

impl Notes {
    fn file() -> PathBuf {
        home().join("memory").join("notes.md")
    }

    pub fn load() -> String {
        fs::read_to_string(Self::file()).unwrap_or_default()
    }

    /// 加一条或者去掉含有某段文字的几条。
    pub fn change(add: Option<&str>, remove: Option<&str>) -> Result<String, String> {
        let mut lines: Vec<String> = Self::load().lines().map(str::to_string).collect();
        if let Some(old) = remove.filter(|t| !t.trim().is_empty()) {
            let before = lines.len();
            lines.retain(|l| !l.contains(old));
            if lines.len() == before {
                return Err(format!("没有含有“{old}”的一条"));
            }
        }
        if let Some(new) = add.map(str::trim).filter(|t| !t.is_empty()) {
            lines.push(format!("- {}", new.replace('\n', " ")));
        }
        let extra = lines.len().saturating_sub(100);
        lines.drain(..extra);
        let text = lines.join("\n");
        fs::create_dir_all(home().join("memory"))
            .and_then(|()| fs::write(Self::file(), &text))
            .map_err(|e| format!("记不下来：{e}"))?;
        Ok(if text.is_empty() { "现在什么都没有记。".into() } else { format!("记着这些：\n{text}") })
    }
}

/// 做好的软件放在这里，每个一个 exe。
pub fn shelf() -> PathBuf {
    home().join("软件")
}

/// 某个应用的 exe。名字可能改过，所以看里面写的是哪个应用。
pub fn find_exe(app: &str) -> Option<PathBuf> {
    let list = fs::read_dir(shelf()).into_iter().flatten().flatten().map(|e| e.path());
    list.filter(|p| p.extension().is_some_and(|e| e == "exe"))
        .find(|p| Package::read(p).is_some_and(|p| p.about.name == app))
}

/// 应用的数据。
pub fn data(app: &str) -> PathBuf {
    home().join("data").join(app)
}

/// 复制一份应用的数据，给没有在这里运行的应用试新版本用。锁和写到一半的文件不要。
pub fn copy_data(app: &str, to: &Path) -> Result<(), String> {
    for e in fs::read_dir(data(app)).into_iter().flatten().flatten() {
        if e.path().extension().is_some_and(|e| e == "keep") {
            fs::copy(e.path(), to.join(e.file_name()))
                .map_err(|e| format!("复制数据时出错：{e}"))?;
        }
    }
    Ok(())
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

#[derive(Clone)]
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
        if !Self::is_source(path) {
            return Err(format!(
                "`{path}` 不行：代码只用 X 写。能写 x.pack 和 {}；界面放在 ui/ 里，能写 {}",
                KINDS.join("、"),
                site::KINDS.join("、")
            ));
        }
        Ok(self.root.join(parts.iter().collect::<PathBuf>()))
    }

    fn is_source(path: &str) -> bool {
        match path.strip_prefix("ui/") {
            Some(path) => site::KINDS.iter().any(|k| path.ends_with(k)),
            None => path == "x.pack" || KINDS.iter().any(|k| path.ends_with(k)),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 界面。还没有 `ui/index.html` 时返回 `None`。
    pub fn site(&self) -> Result<Option<Site>, String> {
        let mut files = BTreeMap::new();
        for (path, _) in self.files() {
            if let Some(name) = path.strip_prefix("ui/") {
                files.insert(name.to_string(), self.read(&path)?.into_bytes());
            }
        }
        if !files.contains_key("index.html") {
            return Ok(None);
        }
        let look = files.get("app.json").ok_or("还没有 ui/app.json，写上软件的名字和窗口大小")?;
        let look = Look::read(&String::from_utf8_lossy(look))?;
        Ok(Some(Site { look, files: files.into() }))
    }

    fn versions_dir(&self) -> PathBuf {
        home().join("versions").join(&self.name)
    }

    /// 交付过的版本，从旧到新。
    pub fn versions(&self) -> Vec<u32> {
        let list = fs::read_dir(self.versions_dir()).into_iter().flatten().flatten();
        let mut all: Vec<u32> = list.filter_map(|e| e.file_name().to_str()?.parse().ok()).collect();
        all.sort();
        all
    }

    /// 源码存一份，以后可以退回来。留最近二十版。
    pub fn keep_version(&self, n: u32) -> Result<(), String> {
        self.copy_source(&self.versions_dir().join(n.to_string()))?;
        for old in self.versions().iter().rev().skip(20) {
            let _ = fs::remove_dir_all(self.versions_dir().join(old.to_string()));
        }
        Ok(())
    }

    fn copy_source(&self, to: &Path) -> Result<(), String> {
        for (path, _) in self.files() {
            let to = to.join(&path);
            fs::create_dir_all(to.parent().expect("在目录里"))
                .and_then(|()| fs::copy(self.root.join(&path), &to))
                .map_err(|e| format!("存不了现在的 {path}：{e}"))?;
        }
        Ok(())
    }

    /// 源码换成以前的一版。
    pub fn restore(&self, n: u32) -> Result<(), String> {
        if !self.versions().contains(&n) {
            return Err(format!("没有第 {n} 版，有的是 {:?}", self.versions()));
        }
        self.take_source(&self.versions_dir().join(n.to_string()))
    }

    /// 改之前的样子，一次要求存一份，从旧到新。
    fn befores(&self) -> Vec<PathBuf> {
        let list = fs::read_dir(self.versions_dir().join("before")).into_iter().flatten().flatten();
        let mut all: Vec<u64> = list.filter_map(|e| e.file_name().to_str()?.parse().ok()).collect();
        all.sort();
        all.iter().map(|n| self.versions_dir().join("before").join(n.to_string())).collect()
    }

    /// 开始改以前存一份，用户说撤回时换回来。留最近二十份。
    pub fn keep_before(&self) -> Result<(), String> {
        let all = self.befores();
        let last = all.last().and_then(|p| p.file_name()?.to_str()?.parse::<u64>().ok());
        let next = self.versions_dir().join("before").join((last.unwrap_or(0) + 1).to_string());
        for old in all.iter().rev().skip(19) {
            let _ = fs::remove_dir_all(old);
        }
        self.copy_source(&next)
    }

    /// 源码换回上一次改之前的样子。
    pub fn undo(&self) -> Result<(), String> {
        let last = self.befores().pop().ok_or("没有可以撤回的改动")?;
        self.take_source(&last)?;
        fs::remove_dir_all(&last).map_err(|e| format!("源码换回去了，但是清理时出错：{e}"))
    }

    fn take_source(&self, from: &Path) -> Result<(), String> {
        let from = App { name: self.name.clone(), root: from.into() };
        let files = from.files();
        if files.is_empty() {
            return Err("没有可以换回去的源码".into());
        }
        for (path, _) in self.files() {
            self.delete(&path)?;
        }
        for (path, _) in files {
            self.write(&path, &from.read(&path)?)?;
        }
        Ok(())
    }

    /// 在应用的文件里找一段文字。
    pub fn search(&self, what: &str) -> Result<String, String> {
        let mut out = String::new();
        for (path, _) in self.files() {
            for (n, line) in self.read(&path)?.lines().enumerate() {
                if line.contains(what) {
                    out.push_str(&format!("{path}:{} {}\n", n + 1, line.trim()));
                }
            }
        }
        Ok(if out.is_empty() { format!("没有找到“{what}”") } else { out })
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
                } else if kind.is_file() && App::is_source(&path) {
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

    /// 检查刚写的代码。能机械改的（`let`、`+=`、行尾的分号之类）由 `x check --fix` 直接改好，大模型不用再来一趟。
    /// 返回给大模型看的话。
    pub async fn check(&self) -> String {
        let done = match self.x(&["check", ".", "--fix", "--json"], 60).await {
            Ok(done) => done,
            Err(why) => return format!("检查没有做成：{why}"),
        };
        let found = problems(&done.out);
        let mut text = match (done.ok, found.is_empty()) {
            (true, true) => "检查通过，没有错误。".to_string(),
            (true, false) => format!("检查通过，有警告：\n{found}"),
            (false, _) => format!("检查没有通过：\n{}", or_tail(found, &done)),
        };
        let fixed: Vec<String> = lines(&done.out)
            .filter(|v| v["fixed"].is_string())
            .map(|v| format!("{}:{} {}", v["file"].as_str().unwrap_or(""), v["line"], v["text"].as_str().unwrap_or("")))
            .collect();
        if !fixed.is_empty() {
            text.push_str(&format!("\n这些不合 X 的写法，已经直接改进文件，现在是这样，不用再改：\n{}", fixed.join("\n")));
        }
        text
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
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Image {
    /// 线的全名。
    #[serde(rename = "image")]
    pub strand: String,
    pub path: PathBuf,
    pub net: Vec<String>,
    pub keys: Vec<String>,
    pub listen: Vec<String>,
    /// 要用户放行的文件夹和程序。
    #[serde(default)]
    pub needs: Vec<Need>,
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

/// 没有读到原因时，给出标准错误的最后几行。那里也是空的，就说清楚它是怎么结束的，不能给一段空的话。
fn or_tail(text: String, done: &Output) -> String {
    if !text.is_empty() {
        return text;
    }
    if done.err.trim().is_empty() {
        return format!("x 没有说明原因就结束了（{}）。这不是源码的问题，再试一次", done.status);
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
    fn failures_are_never_silent() {
        let done = |err: &str| Output { ok: false, status: "exit code: 101".into(), out: String::new(), err: err.into() };
        assert_eq!(or_tail("a.x:1:1 错误".into(), &done("x")), "a.x:1:1 错误");
        assert_eq!(or_tail(String::new(), &done("没有线\n")), "没有线");
        assert!(or_tail(String::new(), &done("\n")).contains("exit code: 101"));
    }

    #[test]
    fn paths_stay_inside() {
for good in ["ui/index.html", "ui/lib/list.js", "ui/app.json", "x.pack", "main.x", "web/page.x", "notes.md", "common.x", "console.x"] {
            assert!(app().path(good).is_ok(), "{good}");
        }
        for bad in [
            "ui/a.x", "ui/a.py", "ui/a.ts", "a.js", "a.html", "a.py", "", "../a.x", "/a.x", "C:/a.x", "a\\b.x", "web/../../a.x", ".git/a.x", "a.exe", "a.x ",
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
