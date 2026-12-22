//! 大模型边写边报的进度。

use crate::{model::Delta, ui::Event};

/// 大模型正在写的东西换成一行进度。
#[derive(Default)]
pub(super) struct Progress {
    /// 它说的正在做什么，可能分几段到。
    note: String,
    tool: String,
    args: String,
    shown: String,
}

impl Progress {
    pub(super) fn see(&mut self, d: Delta) -> Option<Event> {
        match d {
            Delta::Note(more) => {
                let first = self.note.is_empty();
                self.note.push_str(&more);
                let text = self.note.trim().to_string();
                return match (text.is_empty(), first) {
                    (true, _) => None,
                    (_, true) => Some(Event::Step(text)),
                    _ => Some(Event::Progress(text)),
                };
            }
            Delta::Call(name) => {
                self.note.clear();
                self.tool = name;
                self.args.clear();
                self.shown.clear();
                return None;
            }
            Delta::Args(more) => self.args.push_str(&more),
        }
        if !matches!(self.tool.as_str(), "write_file" | "edit_file") {
            return None;
        }
        // path 是第一个参数，写内容以前就到了。
        let rest = self.args.split_once("\"path\"")?.1.split_once('"')?.1;
        let (path, rest) = rest.split_once('"')?;
        // 每十行报一次，不闪来闪去。
        let lines = rest.matches("\\n").count() / 10 * 10;
        let first = self.shown.is_empty();
        let text = match lines {
            0 => format!("正在写 {path}"),
            n => format!("正在写 {path}，{n} 行"),
        };
        if text == self.shown {
            return None;
        }
        self.shown = text.clone();
        Some(if first { Event::Step(text) } else { Event::Progress(text) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_shows_the_file() {
        let mut p = Progress::default();
        assert_eq!(p.see(Delta::Note("先看".into())), Some(Event::Step("先看".into())));
        assert_eq!(p.see(Delta::Note("源码".into())), Some(Event::Progress("先看源码".into())));
        assert_eq!(p.see(Delta::Call("write_file".into())), None);
        assert_eq!(p.see(Delta::Args("{\"pa".into())), None);
        let step = p.see(Delta::Args("th\": \"todo.x\", \"content\": \"".into()));
        assert_eq!(step, Some(Event::Step("正在写 todo.x".into())));
        assert_eq!(p.see(Delta::Args("a\\nb".into())), None);
        let more = p.see(Delta::Args("\\n".repeat(12)));
        assert_eq!(more, Some(Event::Progress("正在写 todo.x，10 行".into())));
    }
}
