//! 斜杠命令：在输入框里打 `/`，不经过大模型，马上就做。

use crate::skills;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slash {
    New,
    Resume,
    Compact,
    Plan,
    Undo,
    Free,
    Skills,
    Connect,
    Timers,
    Usage,
    Model,
    Settings,
    Help,
}

/// 中文名、英文名、做什么。
const ALL: [(Slash, &str, &str, &str); 13] = [
    (Slash::Plan, "计划", "plan", "先给计划，你点头以后才动手，例如 /计划 加一个统计页"),
    (Slash::Undo, "撤回", "undo", "撤回上一次改动"),
    (Slash::New, "新对话", "new", "忘掉前面说的，从头开始"),
    (Slash::Resume, "继续", "resume", "接着上次没说完的对话"),
    (Slash::Compact, "整理", "compact", "把很长的对话缩短，记住要紧的"),
    (Slash::Free, "放手", "free", "这次对话里不再一件件问你，有危险的照样问；再打一次恢复"),
    (Slash::Skills, "技能", "skills", "看有哪些技能"),
    (Slash::Connect, "接工具", "mcp", "看接了哪些别人做的工具（MCP）"),
    (Slash::Timers, "定时", "timers", "看定了哪些时"),
    (Slash::Usage, "用量", "usage", "这次对话用了多少"),
    (Slash::Model, "模型", "model", "现在用哪个大模型，换一个"),
    (Slash::Settings, "设置", "settings", "厂商、key、大模型、语音识别"),
    (Slash::Help, "帮助", "help", "看所有命令"),
];

/// `/计划 加一页` 拆成命令和后面的话。不是命令返回 `None`。
pub fn split(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim().strip_prefix('/')?;
    let (name, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    Some((name, rest.trim()))
}

pub fn find(name: &str) -> Option<Slash> {
    let name = name.to_ascii_lowercase();
    ALL.iter().find(|a| a.1 == name || a.2 == name).map(|a| a.0)
}

/// 正在打的是命令时，下面列出对得上的。
pub fn hint(text: &str) -> String {
    let Some((name, _)) = split(text) else { return String::new() };
    let name = name.to_ascii_lowercase();
    let mut lines: Vec<String> = ALL
        .iter()
        .filter(|a| a.1.starts_with(&name) || a.2.starts_with(&name))
        .map(|a| format!("/{}　{}", a.1, a.3))
        .collect();
    let skills = skills::all().into_iter().filter(|s| s.name.to_lowercase().starts_with(&name));
    lines.extend(skills.map(|s| {
        let about: String = s.about.chars().take(40).collect();
        format!("/{}　技能：{about}", s.name)
    }));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands() {
        assert_eq!(split(" /计划 加一页 "), Some(("计划", "加一页")));
        assert_eq!(split("加一页"), None);
        assert_eq!(find("计划"), Some(Slash::Plan));
        assert_eq!(find("Undo"), Some(Slash::Undo));
        assert_eq!(find("没有"), None);
        assert!(hint("/").lines().count() >= ALL.len());
        assert!(hint("/撤").starts_with("/撤回"));
        assert_eq!(hint("撤"), "");
    }
}
