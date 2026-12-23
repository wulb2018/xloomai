//! 技能：写好的做事方法，用到时才读。格式和 Claude Code 的一样，一个文件夹一个，里面有 `SKILL.md`。

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::settings::config;

const MAX: u64 = 200 * 1024;

pub struct Skill {
    pub name: String,
    /// 什么时候用。
    pub about: String,
}

pub fn folder() -> PathBuf {
    config().join("skills")
}

fn good_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 40
        && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

/// 开头 `---` 之间的一项。说明可以写成几行，后面的几行要缩进。
fn field(text: &str, name: &str) -> Option<String> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let head = text.strip_prefix("---\n")?.split("\n---").next()?;
    let mut lines = head.lines();
    let first = lines.find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?.trim();
    let mut all = if matches!(first, ">" | "|" | ">-" | "|-") { String::new() } else { first.to_string() };
    for more in lines.take_while(|l| l.starts_with([' ', '\t'])) {
        if !all.is_empty() {
            all.push(' ');
        }
        all.push_str(more.trim());
    }
    Some(all.trim_matches(['"', '\'']).to_string())
}

pub fn all() -> Vec<Skill> {
    let list = fs::read_dir(folder()).into_iter().flatten().flatten();
    let mut all: Vec<_> = list
        .filter_map(|e| {
            let name = e.file_name().into_string().ok().filter(|n| good_name(n))?;
            let text = fs::read_to_string(e.path().join("SKILL.md")).ok()?;
            Some(Skill { name, about: field(&text, "description").unwrap_or_default() })
        })
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

/// 读一个技能，或者它文件夹里的另一个文件。
pub fn read(name: &str, file: Option<&str>) -> Result<String, String> {
    let dir = folder().join(name);
    if !good_name(name) || !dir.join("SKILL.md").is_file() {
        let names: Vec<_> = all().into_iter().map(|s| s.name).collect();
        return Err(format!("没有技能 {name}，有的是：{}", names.join("、")));
    }
    let path = file.unwrap_or("SKILL.md");
    let safe = path.split('/').all(|p| !p.is_empty() && !p.starts_with('.') && !p.contains(['\\', ':']));
    let full = dir.join(path);
    if !safe || !full.is_file() {
        return Err(format!("技能 {name} 里没有 {path}，有的是：{}", files(&dir)));
    }
    if fs::metadata(&full).map_or(0, |m| m.len()) > MAX {
        return Err(format!("{path} 太大"));
    }
    let text = fs::read_to_string(&full).map_err(|_| format!("{path} 不是文字文件"))?;
    Ok(if file.is_none() { format!("{text}\n\n这个技能的文件：{}", files(&dir)) } else { text })
}

fn files(dir: &Path) -> String {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = format!("{prefix}{}", e.file_name().to_string_lossy());
            match e.file_type() {
                Ok(t) if t.is_dir() && out.len() < 100 => walk(&e.path(), &format!("{name}/"), out),
                Ok(t) if t.is_file() => out.push(name),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out.sort();
    out.join("、")
}

/// 把一套做法存成技能，以后每个软件里的智能体都能用。
pub fn save(name: &str, about: &str, text: &str) -> Result<(), String> {
    if !good_name(name) {
        return Err("技能的名字只含文字、数字、`-` 和 `_`，不超过四十个字".into());
    }
    if about.trim().is_empty() || text.trim().is_empty() {
        return Err("about 写什么时候用，text 写怎么做，都不能空".into());
    }
    let dir = folder().join(name);
    let text = format!("---\nname: {name}\ndescription: {}\n---\n\n{}\n", about.trim().replace('\n', " "), text.trim());
    fs::create_dir_all(&dir)
        .and_then(|()| fs::write(dir.join("SKILL.md"), text))
        .map_err(|e| format!("存不了技能：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_head() {
        let text = "---\nname: a\ndescription: >\n  第一行\n  第二行\nlicense: MIT\n---\n正文 description: b";
        assert_eq!(field(text, "description").unwrap(), "第一行 第二行");
        assert_eq!(field(text, "license").unwrap(), "MIT");
        assert_eq!(field("---\r\ndescription: \"带引号\"\r\n---\r\n", "description").unwrap(), "带引号");
        assert_eq!(field("没有开头", "description"), None);
        assert!(good_name("周报") && good_name("make-docs") && !good_name("..") && !good_name("a/b"));
    }
}
