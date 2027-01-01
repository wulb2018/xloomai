//! 把命令的输出变成文字，记下还没读过的。
use std::collections::VecDeque;

/// 没读的内容太多时，最前面和最后面各留多少个字。出错的原因多半在最后。
const HEAD: usize = 10_000;
const TAIL: usize = 20_000;
/// 一行长过这么多字节就分段处理。
const BLOCK: usize = 4096;

#[derive(Default)]
pub struct Unread {
    /// 还没有结束的一行，没有转换过。
    line: Vec<u8>,
    /// 这一行前面的部分已经交出去了。
    open: bool,
    head: String,
    head_chars: usize,
    tail: VecDeque<(String, usize)>,
    tail_chars: usize,
    skipped_lines: usize,
    skipped_chars: usize,
}

impl Unread {
    pub fn push(&mut self, mut bytes: &[u8]) {
        while let Some(at) = bytes.iter().position(|b| *b == b'\n') {
            self.line.extend(&bytes[..at]);
            bytes = &bytes[at + 1..];
            while self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            self.flush(self.line.len(), "\n");
            self.open = false;
        }
        self.line.extend(bytes);
        while self.line.len() > BLOCK {
            self.flush(whole(&self.line[..BLOCK]), "");
        }
    }

    /// 转换这一行的前 `len` 个字节。
    fn flush(&mut self, len: usize, end: &str) {
        let rest = self.line.split_off(len);
        let line = std::mem::replace(&mut self.line, rest);
        // 进度条用回车回到行首，把前面的盖掉。
        let from = line.iter().rposition(|b| *b == b'\r').map(|at| at + 1);
        let mut text = decode(&line[from.unwrap_or(0)..]);
        if from.is_some() && self.open {
            text.insert(0, '\n');
        }
        if end == "\n" {
            // PowerShell 的表格每行都用空格补满。
            text.truncate(text.trim_end_matches(' ').len());
        }
        text.push_str(end);
        self.open = true;
        self.keep(text);
    }

    fn keep(&mut self, text: String) {
        let chars = text.chars().count();
        if self.tail.is_empty() && self.head_chars + chars <= HEAD {
            self.head_chars += chars;
            self.head.push_str(&text);
            return;
        }
        self.tail_chars += chars;
        self.tail.push_back((text, chars));
        while self.tail_chars > TAIL {
            let Some((text, chars)) = self.tail.pop_front() else {
                break;
            };
            self.tail_chars -= chars;
            self.skipped_chars += chars;
            self.skipped_lines += text.matches('\n').count();
        }
    }

    pub fn take(&mut self) -> String {
        // 没有换行的提示和进度也要能看到。回车可能是换行的前一半，等下一个字节来了再说。
        let len = self.line.len() - usize::from(self.line.last() == Some(&b'\r'));
        let len = whole(&self.line[..len]);
        if len > 0 {
            self.flush(len, "");
        }
        let mut out = std::mem::take(&mut self.head);
        if self.skipped_chars > 0 {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            let lines = match self.skipped_lines {
                0 => String::new(),
                n => format!("{n} lines, "),
            };
            out += &format!("... skipped {lines}{} characters ...\n", self.skipped_chars);
        }
        out.extend(self.tail.drain(..).map(|(text, _)| text));
        (self.head_chars, self.tail_chars) = (0, 0);
        (self.skipped_lines, self.skipped_chars) = (0, 0);
        out
    }
}

/// 从头数到最后一个完整的字，有多少个字节。
fn whole(bytes: &[u8]) -> usize {
    match std::str::from_utf8(bytes) {
        Ok(_) => bytes.len(),
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        // 系统代码页：不小于 0x81 的字节后面还有一个。
        Err(_) => {
            let mut at = 0;
            while at < bytes.len() {
                at += if bytes[at] > 0x80 { 2 } else { 1 };
            }
            if at > bytes.len() {
                bytes.len() - 1
            } else {
                at
            }
        }
    }
}

/// 现在的程序大多输出 UTF-8，老程序用系统代码页。一行一行地认，混在一起也不会乱。
fn decode(bytes: &[u8]) -> String {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(_) => crate::system::decode(bytes),
    };
    // UTF-8 的开头标记，还有写 UTF-16 的程序隔一个字节一个的零，都看不见。
    text.replace(['\0', '\u{feff}'], "")
}
