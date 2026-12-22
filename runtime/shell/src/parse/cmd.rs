//! `cmd /c` 后面的那段命令。
use super::{Parsed, Word};

pub fn parse(line: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let mut words = vec![];
    let mut word: Option<String> = None;
    let mut quoted = false;
    // 下一个词是重定向的文件，`true` 是写。
    let mut redirect: Option<bool> = None;
    let mut chars = line.chars().peekable();
    loop {
        let c = chars.next();
        match c {
            Some('"') => {
                quoted = !quoted;
                word.get_or_insert_default();
                continue;
            }
            Some(c) if quoted => {
                word.get_or_insert_default().push(c);
                continue;
            }
            Some('^') => {
                word.get_or_insert_default().extend(chars.next());
                continue;
            }
            Some(c) if !" \t,;=&|<>()\r\n".contains(c) => {
                word.get_or_insert_default().push(c);
                continue;
            }
            _ => {}
        }
        // 词结束了。
        if let Some(text) = word.take() {
            let handle = matches!(c, Some('<' | '>'))
                && text.len() == 1
                && text.as_bytes()[0].is_ascii_digit();
            let text = if text.contains('%') {
                Word::Unknown(text)
            } else {
                Word::of(text)
            };
            match redirect.take() {
                Some(true) => parsed.writes.push(text),
                Some(false) => {}
                None if handle => {}
                None => words.push(text),
            }
        }
        match c {
            Some('>') => {
                while chars.next_if_eq(&'>').is_some() {}
                redirect = Some(true);
                if chars.next_if_eq(&'&').is_some() {
                    // `2>&1`
                    chars.next();
                    redirect = None;
                }
            }
            Some('<') => redirect = Some(false),
            Some('&' | '|' | '(' | ')' | '\r' | '\n') | None => {
                if !words.is_empty() {
                    parsed.calls.push(std::mem::take(&mut words));
                }
                if c.is_none() {
                    break;
                }
            }
            _ => {}
        }
    }
    for call in &mut parsed.calls {
        // `@echo`、`if exist a 命令`、`for %i in (…) do 命令`。
        if let Some(Word::Text(name)) = call.first_mut() {
            *name = name.trim_start_matches('@').into();
        }
        let is = |w: &Word, name: &str| w.text().is_some_and(|t| t.eq_ignore_ascii_case(name));
        if let Some(at) = call.iter().position(|w| is(w, "do") || is(w, "else")) {
            call.drain(..=at);
        } else if is(&call[0], "if") {
            let skip = call
                .iter()
                .skip(1)
                .take_while(|w| is(w, "not") || is(w, "/i"))
                .count();
            // `exist 文件`、`defined 名字`、`errorlevel 1`、`a==b`（`=` 是分隔符，成了两个词）。
            call.drain(..(3 + skip).min(call.len()));
        }
    }
    parsed.calls.retain(|c| !c.is_empty());
    parsed
}
