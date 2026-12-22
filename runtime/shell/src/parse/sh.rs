//! `sh` 的命令。
use super::{Parsed, Word};
use std::iter::Peekable;
use std::str::Chars;

/// 后面还是一条命令的词。
const KEYWORDS: &[&str] = &[
    "if", "then", "elif", "else", "while", "until", "do", "!", "{", "}", "fi", "done", "esac",
];

pub fn parse(command: &str) -> Parsed {
    let mut reader = Reader {
        chars: command.chars().peekable(),
        parsed: Parsed::default(),
    };
    reader.list(None);
    reader.parsed
}

struct Reader<'a> {
    chars: Peekable<Chars<'a>>,
    parsed: Parsed,
}

#[derive(Default)]
struct Line {
    words: Vec<Word>,
    /// 重定向，等着读文件名：`Some(true)` 是写。
    redirect: Option<bool>,
    /// 还没读到内容的 here 文档：结束的那一行，要不要展开。
    here: Vec<(String, bool)>,
    wants_here: bool,
}

impl Reader<'_> {
    fn list(&mut self, end: Option<char>) {
        let mut line = Line::default();
        let mut depth = 0;
        loop {
            match self.chars.peek().copied() {
                None => break,
                Some(c) if Some(c) == end && depth == 0 => {
                    self.chars.next();
                    break;
                }
                Some(' ' | '\t') => {
                    self.chars.next();
                }
                Some('#') => while self.chars.next_if(|c| *c != '\n').is_some() {},
                Some('\n') => {
                    self.chars.next();
                    self.finish(&mut line);
                    for (stop, expands) in std::mem::take(&mut line.here) {
                        self.here(&stop, expands);
                    }
                }
                Some(';' | '&' | '|') => {
                    self.chars.next();
                    self.finish(&mut line);
                }
                Some('(') => {
                    self.chars.next();
                    depth += 1;
                    // `名字()` 是定义函数。
                    line.words.clear();
                }
                Some(')') => {
                    self.chars.next();
                    if depth > 0 {
                        depth -= 1;
                        self.finish(&mut line);
                    } else {
                        // `case` 里的 `样子)`。
                        line.words.clear();
                    }
                }
                Some(c @ ('<' | '>')) => {
                    self.chars.next();
                    self.redirect(c, &mut line);
                }
                Some(_) => {
                    let (word, quoted) = self.word(end);
                    self.add(word, quoted, &mut line);
                }
            }
        }
        self.finish(&mut line);
    }

    fn redirect(&mut self, c: char, line: &mut Line) {
        // `2>` 前面的数字已经当成词了。
        let digit = |w: &Word| matches!(w.text(), Some(t) if t.len() == 1 && t.as_bytes()[0].is_ascii_digit());
        if line.words.len() > 1 && line.words.last().is_some_and(digit) {
            line.words.pop();
        }
        line.redirect = Some(c == '>');
        match self.chars.peek() {
            Some('>' | '|') => {
                self.chars.next();
            }
            Some('&') => {
                // `>&2`；`>&文件` 是写文件。
                self.chars.next();
                if self
                    .chars
                    .next_if(|c| c.is_ascii_digit() || *c == '-')
                    .is_some()
                {
                    line.redirect = None;
                }
            }
            Some('<') => {
                self.chars.next();
                if self.chars.next_if_eq(&'<').is_none() {
                    self.chars.next_if_eq(&'-');
                    line.wants_here = true;
                }
            }
            _ => {}
        }
    }

    fn add(&mut self, word: Word, quoted: bool, line: &mut Line) {
        if std::mem::take(&mut line.wants_here) {
            line.redirect = None;
            if let Word::Text(stop) | Word::Unknown(stop) = word {
                line.here.push((stop, !quoted));
            }
            return;
        }
        if let Some(writes) = line.redirect.take() {
            if writes {
                self.parsed.writes.push(word);
            }
            return;
        }
        if line.words.is_empty() && !quoted {
            if let Word::Text(t) | Word::Unknown(t) = &word {
                let name = t.split('=').next().unwrap_or_default();
                let assigns = t.contains('=')
                    && !name.is_empty()
                    && name.chars().all(|c| c.is_alphanumeric() || c == '_');
                if assigns || KEYWORDS.contains(&t.as_str()) {
                    return;
                }
            }
        }
        line.words.push(word);
    }

    fn finish(&mut self, line: &mut Line) {
        line.redirect = None;
        let words = std::mem::take(&mut line.words);
        let is = |name: &str| words.first().and_then(Word::text) == Some(name);
        if !words.is_empty() && !is("for") && !is("case") {
            self.parsed.calls.push(words);
        }
    }

    /// 读一个词，返回它有没有加引号。
    fn word(&mut self, end: Option<char>) -> (Word, bool) {
        let mut text = String::new();
        let mut quoted = false;
        while let Some(c) = self.chars.peek().copied() {
            if " \t\n;&|()<>".contains(c) || Some(c) == end {
                break;
            }
            self.chars.next();
            match c {
                '\\' => match self.chars.next() {
                    Some('\n') | None => {}
                    Some(c) => text.push(c),
                },
                '\'' => {
                    quoted = true;
                    text.extend(self.chars.by_ref().take_while(|c| *c != '\''));
                }
                '"' => {
                    quoted = true;
                    self.quoted(&mut text);
                }
                '$' | '`' => self.expand(c, &mut text),
                c => text.push(c),
            }
        }
        (Word::of(text), quoted)
    }

    fn quoted(&mut self, text: &mut String) {
        while let Some(c) = self.chars.next() {
            match c {
                '"' => return,
                '\\' => text.extend(self.chars.next()),
                '$' | '`' => self.expand(c, text),
                c => text.push(c),
            }
        }
    }

    /// 变量和 `$(命令)`。留一个 `$` 在文字里，表示这里不知道是什么。
    fn expand(&mut self, c: char, text: &mut String) {
        text.push('$');
        if c == '`' {
            self.list(Some('`'));
        } else if self.chars.next_if_eq(&'(').is_some() {
            self.list(Some(')'));
        } else if self.chars.next_if_eq(&'{').is_some() {
            self.chars.by_ref().take_while(|c| *c != '}').for_each(drop);
        }
    }

    fn here(&mut self, stop: &str, expands: bool) {
        loop {
            let line: String = self.chars.by_ref().take_while(|c| *c != '\n').collect();
            if line.trim_start_matches('\t') == stop || self.chars.peek().is_none() {
                return;
            }
            if expands && (line.contains("$(") || line.contains('`')) {
                let mut inner = Reader {
                    chars: line.chars().peekable(),
                    parsed: std::mem::take(&mut self.parsed),
                };
                inner.quoted(&mut String::new());
                self.parsed = inner.parsed;
            }
        }
    }
}
