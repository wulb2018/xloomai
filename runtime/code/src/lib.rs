//! 问语言服务器 `x lsp`：名字在哪里定义、哪里用到、是什么意思。回答是给大模型看的文字。
//!
//! 接口都是阻塞的，几个线程可以同时用，会排队。每次问以前都把磁盘上的内容告诉语言服务器，
//! 所以刚改过的文件也算数。语言服务器出错退出了，下一次问的时候自动重新启动。

mod client;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeSet, HashMap},
    path::{Component, Path, PathBuf},
    sync::Mutex,
};

use client::{Client, Fault};
use serde_json::{json, Value};

/// 一次最多列出这么多处。
const MOST: usize = 200;

/// 一个项目。
pub struct Code {
    x: PathBuf,
    folder: PathBuf,
    /// 出错退出以后是空的。
    client: Mutex<Option<Client>>,
}

/// 文件的内容，按路径放。
type Files = HashMap<PathBuf, String>;

impl Code {
    /// `x` 是编译器的路径，`folder` 是项目目录。
    pub fn start(x: &Path, folder: &Path) -> Result<Self, String> {
        // `canonicalize` 给的 `\\?\E:\a` 换成平常的写法。
        let text = folder.to_string_lossy();
        let plain = text
            .strip_prefix(r"\\?\")
            .filter(|t| t.as_bytes().get(1) == Some(&b':'));
        let folder = plain.map_or(folder, Path::new);
        let folder =
            std::path::absolute(folder).map_err(|e| format!("invalid project folder: {e}"))?;
        if !folder.is_dir() {
            return Err(format!("project folder not found: {}", folder.display()));
        }
        let client = Client::start(x)?;
        Ok(Self {
            x: x.into(),
            folder,
            client: Mutex::new(Some(client)),
        })
    }

    /// 名字在哪里定义。`name` 可以是 `query`，也可以是 `search.query`，指最后一段。
    ///
    /// 行号不准也没关系：那一行没有这个名字时，用离它最近的一处，并且在回答里说明。
    pub fn definition(&self, file: &str, line: u32, name: &str) -> Result<String, String> {
        self.look(file, line, name, "textDocument/definition", |files, got| {
            self.places(files, got).join("\n")
        })?
        .ok_or_else(|| format!("no definition found for `{name}`; built-in names and words in comments or strings have no definition"))
    }

    /// 名字在哪些地方用到，包括定义的那一处。
    pub fn references(&self, file: &str, line: u32, name: &str) -> Result<String, String> {
        self.look(file, line, name, "textDocument/references", |files, got| {
            let mut all = self.places(files, got);
            let more = all.len().saturating_sub(MOST);
            all.truncate(MOST);
            if more > 0 {
                all.push(format!("({more} more not listed)"));
            }
            all.join("\n")
        })?
        .ok_or_else(|| format!("no use of `{name}` found; built-in names and words in comments or strings cannot be looked up"))
    }

    /// 哪些线提供这个接口。`name` 是接口的成员时，是那些线里实现它的函数。
    pub fn implementations(&self, file: &str, line: u32, name: &str) -> Result<String, String> {
        self.look(
            file,
            line,
            name,
            "textDocument/implementation",
            |files, got| self.places(files, got).join("\n"),
        )?
        .ok_or_else(|| format!("no strand provides `{name}`; only interfaces and their members can be looked up this way"))
    }

    /// 名字的类型和文档。
    pub fn about(&self, file: &str, line: u32, name: &str) -> Result<String, String> {
        self.look(file, line, name, "textDocument/hover", |_, got| {
            got["contents"]["value"].as_str().unwrap_or("").to_string()
        })?
        .ok_or_else(|| {
            format!("nothing known about `{name}`; it may be in a comment or string, or misspelled")
        })
    }

    /// 一个文件里有哪些线、工具、函数、记录。缩进和原文一样，看得出谁在谁里面。
    pub fn outline(&self, file: &str) -> Result<String, String> {
        let path = self.path(file)?;
        let (files, got) = self.ask(
            &path,
            "textDocument/documentSymbol",
            |uri| json!({"textDocument": {"uri": uri}}),
        )?;
        let mut lines = BTreeSet::new();
        gather(&got, &mut lines);
        let all: Vec<_> = lines
            .into_iter()
            .map(|n| self.show(&files, &path, n, false))
            .collect();
        if all.is_empty() {
            return Err(format!(
                "no declarations in {file}, or the file cannot be parsed"
            ));
        }
        Ok(all.join("\n"))
    }

    /// 在这一行里找到名字，问语言服务器，把回答换成文字。没有回答时是 `None`。
    fn look(
        &self,
        file: &str,
        line: u32,
        name: &str,
        method: &str,
        tell: impl Fn(&Files, &Value) -> String,
    ) -> Result<Option<String>, String> {
        let path = self.path(file)?;
        let name = name.trim();
        if name.is_empty() {
            return Err("missing the name to look up".into());
        }
        let text = read(&path).ok_or_else(|| format!("cannot read {file}"))?;
        let (at, columns) =
            find(&text, line, name).ok_or_else(|| format!("no name `{name}` in {file}"))?;
        let mut out: Vec<String> = Vec::new();
        for column in columns {
            let (files, got) = self.ask(&path, method, |uri| {
                json!({
                    "textDocument": {"uri": uri},
                    "position": {"line": at, "character": column},
                    "context": {"includeDeclaration": true},
                })
            })?;
            let one = tell(&files, &got);
            // 一行里同一个名字可能出现几次，指的常常是同一个东西。
            if !one.is_empty() && !out.contains(&one) {
                out.push(one);
            }
        }
        if out.is_empty() {
            return Ok(None);
        }
        if out.len() > 1 {
            out.insert(
                0,
                format!("({} different `{name}` on this line, in order)", out.len()),
            );
        }
        if at + 1 != line {
            out.insert(
                0,
                format!("(no `{name}` on line {line}; this is line {})", at + 1),
            );
        }
        Ok(Some(out.join("\n")))
    }

    /// 先把磁盘上的内容告诉语言服务器，再问。它退出了就重新启动，再试一次。
    fn ask(
        &self,
        path: &Path,
        method: &str,
        params: impl Fn(&str) -> Value,
    ) -> Result<(Files, Value), String> {
        let files = self.gather_files(path)?;
        let mut client = self.client.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..2 {
            let mut c = match client.take() {
                Some(c) => c,
                None => Client::start(&self.x)?,
            };
            match c
                .sync(&files)
                .and_then(|()| c.ask(method, params(&client::to_uri(path))))
            {
                Ok(got) => {
                    *client = Some(c);
                    return Ok((files, got));
                }
                Err(Fault::Gone) => {}
                // 它可能卡住了，丢掉，下一次重新启动。
                Err(e) => return Err(e.into()),
            }
        }
        Err(Fault::Gone.into())
    }

    /// 用户写的路径 → 真的路径。只看项目里的。
    fn path(&self, file: &str) -> Result<PathBuf, String> {
        let mut path = self.folder.clone();
        let given = Path::new(file.trim());
        for part in given
            .strip_prefix(&self.folder)
            .unwrap_or(given)
            .components()
        {
            match part {
                Component::Normal(name) => path.push(name),
                Component::CurDir => {}
                Component::ParentDir if path != self.folder => {
                    path.pop();
                }
                _ => return Err(format!("{file} is not in the project folder")),
            }
        }
        if !is_x(&path) {
            return Err(format!("only .x files can be looked up; {file} is not one"));
        }
        if !path.is_file() {
            return Err(format!("file not found: {file}"));
        }
        // Windows 上 `Search.x` 和 `search.x` 是同一个文件，语言服务器却分大小写：换成磁盘上的写法。
        if cfg!(windows) {
            if let (Ok(real), Ok(top)) = (path.canonicalize(), self.folder.canonicalize()) {
                if let Ok(short) = real.strip_prefix(top) {
                    return Ok(self.folder.join(short));
                }
            }
        }
        Ok(path)
    }

    /// 和这个文件一起分析的所有文件：包里的每个 `.x`，不在包里时只有它自己。
    fn gather_files(&self, path: &Path) -> Result<Files, String> {
        let mut files = Files::new();
        let root = path
            .ancestors()
            .skip(1)
            .find(|d| d.join("x.pack").is_file());
        if let Some(root) = root {
            walk(root, &mut files);
        }
        // 不能只靠上面的：它可能在跳过的目录里。
        let text = read(path).ok_or_else(|| format!("cannot read {}", self.name(path)))?;
        files.insert(path.into(), text);
        Ok(files)
    }

    /// 给大模型看的路径：相对项目目录，用 `/`。标准库写成模块名。
    fn name(&self, path: &Path) -> String {
        if let Ok(short) = path.strip_prefix(&self.folder) {
            return short.to_string_lossy().replace('\\', "/");
        }
        let std = path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|d| d.to_string_lossy().starts_with("x-std-"));
        match path.file_stem() {
            Some(module) if std => format!("standard library std.{}", module.to_string_lossy()),
            _ => path.to_string_lossy().replace('\\', "/"),
        }
    }

    /// `路径:行 那一行的内容`，`line` 从 0 开始。
    fn show(&self, files: &Files, path: &Path, line: u64, trim: bool) -> String {
        let from_disk = || read(path).unwrap_or_default();
        let text = files.get(path).map_or_else(from_disk, Clone::clone);
        let content = text.lines().nth(line as usize).unwrap_or("").trim_end();
        let content = if trim { content.trim_start() } else { content };
        format!("{}:{} {content}", self.name(path), line + 1)
    }

    /// 语言服务器给的一处或者几处，换成文字，同一行只算一次。
    fn places(&self, files: &Files, got: &Value) -> Vec<String> {
        let one = std::slice::from_ref(got);
        let mut all: Vec<_> = got
            .as_array()
            .map_or(one, Vec::as_slice)
            .iter()
            .filter_map(|v| {
                let path = client::from_uri(v["uri"].as_str()?)?;
                Some((path, v["range"]["start"]["line"].as_u64()?))
            })
            .collect();
        all.sort();
        all.dedup();
        all.into_iter()
            .map(|(path, line)| self.show(files, &path, line, true))
            .collect()
    }
}

fn is_x(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "x")
}

/// 文件的内容，去掉开头的 BOM：语言服务器数行和列时不算它。
fn read(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(
        text.strip_prefix('\u{feff}')
            .map(Into::into)
            .unwrap_or(text),
    )
}

/// 目录里所有的 `.x`。不进隐藏的目录和放编译结果的 `target`，不跟着链接走。
fn walk(dir: &Path, out: &mut Files) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        let path = entry.path();
        if kind.is_dir() && name != "target" && !name.to_string_lossy().starts_with('.') {
            walk(&path, out);
        } else if kind.is_file() && is_x(&path) {
            if let Some(text) = read(&path) {
                out.insert(path, text);
            }
        }
    }
}

/// 名字在哪一行（从 0 开始）、哪几列（UTF-16，从 0 开始）。先看 `line`（从 1 开始），没有再看最近的。
fn find(text: &str, line: u32, name: &str) -> Option<(u32, Vec<u32>)> {
    let want = i64::from(line) - 1;
    let last = name.rfind('.').map_or(0, |n| n + 1);
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    text.lines()
        .enumerate()
        .filter_map(|(n, row)| {
            let columns: Vec<_> = row
                .match_indices(name)
                .filter(|(at, _)| {
                    !word(row[..*at].chars().next_back())
                        && !word(row[at + name.len()..].chars().next())
                })
                .map(|(at, _)| row[..at + last].encode_utf16().count() as u32)
                .collect();
            (!columns.is_empty()).then_some((n as u32, columns))
        })
        .min_by_key(|(n, _)| (i64::from(*n) - want).abs())
}

/// 大纲里每一项在哪一行。
fn gather(items: &Value, out: &mut BTreeSet<u64>) {
    for item in items.as_array().into_iter().flatten() {
        if let Some(line) = item["selectionRange"]["start"]["line"].as_u64() {
            out.insert(line);
        }
        gather(&item["children"], out);
    }
}
