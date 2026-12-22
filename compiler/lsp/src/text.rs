//! 源码里的位置：编译器用"第几行第几个字符"（从 1 开始），LSP 用"第几行第几个 UTF-16 单元"（从 0 开始）。

use x_syntax::ast::Pos;
use x_syntax::lexer::lex;
use x_syntax::token::{Tok, Token, P};

/// 一个文件的文字、各行的起点和词法单元。
pub struct Src {
    chars: Vec<char>,
    /// 每行第一个字符的下标。
    lines: Vec<usize>,
    pub toks: Vec<Token>,
}

impl Src {
    pub fn new(text: &str) -> Src {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let chars: Vec<char> = text.chars().collect();
        let mut lines = vec![0];
        lines.extend(chars.iter().enumerate().filter(|(_, c)| **c == '\n').map(|(i, _)| i + 1));
        Src { chars, lines, toks: lex(text).tokens }
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// 第 `line` 行（从 1 开始）的文字，不含换行。
    pub fn line(&self, line: u32) -> &[char] {
        let k = (line as usize).saturating_sub(1);
        let Some(&a) = self.lines.get(k) else { return &[] };
        let mut b = self.lines.get(k + 1).map_or(self.chars.len(), |n| n - 1);
        if b > a && self.chars[b - 1] == '\r' {
            b -= 1;
        }
        &self.chars[a..b]
    }

    /// 编译器的位置 → LSP 的位置。列超出行尾时算作行尾。
    pub fn to_lsp(&self, line: u32, col: u32) -> (u32, u32) {
        let l = self.line(line);
        let n = (col as usize).saturating_sub(1).min(l.len());
        (line.saturating_sub(1), l[..n].iter().map(|c| c.len_utf16() as u32).sum())
    }

    /// LSP 的位置 → 编译器的位置。
    pub fn from_lsp(&self, line: u32, unit: u32) -> Pos {
        let mut left = unit;
        let mut col = 1;
        for c in self.line(line + 1) {
            let n = c.len_utf16() as u32;
            if left < n {
                break;
            }
            left -= n;
            col += 1;
        }
        Pos { line: line + 1, col }
    }

    /// 字符下标。
    pub fn offset(&self, p: Pos) -> usize {
        let a = self.lines.get((p.line as usize).saturating_sub(1)).copied().unwrap_or(self.chars.len());
        (a + (p.col as usize).saturating_sub(1)).min(self.chars.len())
    }

    pub fn slice(&self, a: usize, b: usize) -> String {
        self.chars[a.min(self.chars.len())..b.min(self.chars.len())].iter().filter(|c| **c != '\r').collect()
    }

    /// 从 `p` 起的词法单元的序号。
    pub fn tok_at(&self, p: Pos) -> Option<usize> {
        self.toks.binary_search_by_key(&(p.line, p.col), |t| (t.line, t.col)).ok()
    }

    /// 诊断标出的范围：从 `p` 起的那个词法单元；`p` 在字符串里时是从那里起的一个词。返回结束的列。
    pub fn end_col(&self, p: Pos) -> u32 {
        let l = self.line(p.line);
        let at = (p.col as usize).saturating_sub(1);
        if let Some(t) = self.tok_at(p).map(|i| &self.toks[i]).filter(|t| t.end > t.start) {
            return (at + (t.end - t.start)).min(l.len()).max(at) as u32 + 1;
        }
        let word = l.get(at..).unwrap_or(&[]).iter().take_while(|c| is_word(**c)).count();
        (at + word.max(1)) as u32 + 1
    }

    /// `p` 左边正在写的词从哪一列开始。
    pub fn word_start(&self, p: Pos) -> u32 {
        let l = self.line(p.line);
        let at = ((p.col as usize).saturating_sub(1)).min(l.len());
        (at - l[..at].iter().rev().take_while(|c| is_word(**c)).count()) as u32 + 1
    }

    /// 从 `p` 起的一段声明的原文。`stop` 决定在哪里停：
    /// `Head` 停在函数体的 `{` 前面，`Whole` 带上整个 `{ }`，`Part` 停在同一层的逗号、右括号或行尾。
    pub fn decl(&self, p: Pos, stop: Stop) -> String {
        let Some(i) = self.tok_at(p) else { return String::new() };
        let mut depth = 0i32;
        let mut end = self.toks[i].end;
        for t in &self.toks[i..] {
            match &t.tok {
                Tok::P(P::LBrace) if depth == 0 && stop == Stop::Head => break,
                Tok::P(P::LParen | P::LBracket | P::LBrace) => depth += 1,
                Tok::P(P::RParen | P::RBracket | P::RBrace) => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                Tok::P(P::Comma) if depth == 0 && stop == Stop::Part => break,
                Tok::NL if depth == 0 => break,
                Tok::Eof => break,
                Tok::NL => continue,
                _ => {}
            }
            end = t.end;
        }
        self.dedent(p, self.offset(p), end)
    }

    /// 取一段原文，去掉第二行起多出来的缩进。
    fn dedent(&self, p: Pos, a: usize, b: usize) -> String {
        let pad = (p.col as usize).saturating_sub(1);
        self.slice(a, b)
            .lines()
            .enumerate()
            .map(|(k, l)| {
                if k == 0 {
                    return l.to_string();
                }
                let n = l.chars().take(pad).take_while(|c| *c == ' ').count();
                l[n..].to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Head,
    Whole,
    Part,
}

pub fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// 两份文字里同一行的对应关系：开头相同的行一一对应，结尾相同的行也一一对应，中间改过的行没有对应。
pub fn map_line(from: &Src, to: &Src, line: u32) -> Option<u32> {
    let (n, m) = (from.line_count(), to.line_count());
    let same = |a: usize, b: usize| from.line(a as u32 + 1) == to.line(b as u32 + 1);
    let k = (line as usize).checked_sub(1)?;
    if k >= n {
        return None;
    }
    if (0..=k).all(|i| i < m && same(i, i)) {
        return Some(line);
    }
    let back = n - 1 - k;
    if back < m && (0..=back).all(|i| same(n - 1 - i, m - 1 - i)) {
        return Some((m - back) as u32);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_columns() {
        let s = Src::new("a = \"数😀\" + b\r\nc\n");
        // `b` 是第 12 个字符；😀 在 UTF-16 里占两个单元。
        assert_eq!(s.to_lsp(1, 12), (0, 12));
        assert_eq!(s.from_lsp(0, 12), Pos { line: 1, col: 12 });
        assert_eq!(s.to_lsp(1, 99), (0, 13));
        assert_eq!(s.line(2), ['c']);
        assert_eq!(s.line(9), [] as [char; 0]);
    }

    #[test]
    fn lines_map_around_an_edit() {
        let a = Src::new("1\n2\n3\n4\n");
        let b = Src::new("1\n2\nx\ny\n4\n");
        assert_eq!(map_line(&a, &b, 2), Some(2));
        assert_eq!(map_line(&a, &b, 3), None);
        assert_eq!(map_line(&a, &b, 4), Some(5));
        assert_eq!(map_line(&b, &a, 5), Some(4));
    }

    #[test]
    fn declaration_text() {
        let s = Src::new("    fn add(\n        a: I64,\n        b: I64,\n    ) -> I64 {\n        return a\n    }\n");
        assert_eq!(s.decl(Pos { line: 1, col: 5 }, Stop::Head), "fn add(\n    a: I64,\n    b: I64,\n) -> I64");
        assert_eq!(s.decl(Pos { line: 2, col: 9 }, Stop::Part), "a: I64");
    }
}
