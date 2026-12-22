//! 括号、缩进、引号写坏了的文件里，把写坏的声明抹掉，剩下的照样能分析。
//! （别的语法错误不用管：语法分析会跳过出错的语句接着读。）
//!
//! X 的缩进必须和大括号一致（spec/grammar.md 第 4 节），所以不用管括号配不配对，
//! 按缩进就能把文件切成一个个声明，线再切成一个个成员。抹掉的地方换成空格，别处的位置不变。

/// 抹掉写坏的声明；`keep` 是光标所在的行（从 0 开始），它所在的声明不抹。抹完仍然读不懂也返回。
pub fn mend(text: &str, test: bool, keep: Option<usize>) -> String {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let ok = |s: &str| x_syntax::parse_source_as(s, test).file.is_some();
    for (a, b) in chunks(&lines, 0..lines.len(), 0) {
        if ok(&lines[a..b].join("\n")) {
            continue;
        }
        let here = keep.is_some_and(|k| (a..b).contains(&k));
        // 线：只抹坏掉的成员。
        let head = (a..b).find(|i| lines[*i].starts_with("strand "));
        let tail = (a..b).rev().find(|i| lines[*i].trim_end() == "}");
        if let (Some(h), Some(t)) = (head, tail) {
            let wrap = |inner: &str| format!("{}\n{inner}\n}}\n", lines[h]);
            let bad: Vec<_> = chunks(&lines, h + 1..t, 4)
                .into_iter()
                .filter(|(a, b)| !keep.is_some_and(|k| (*a..*b).contains(&k)) && !ok(&wrap(&lines[*a..*b].join("\n"))))
                .collect();
            for (a, b) in bad {
                blank(&mut lines[a..b]);
            }
            if here || ok(&lines[a..b].join("\n")) {
                continue;
            }
        }
        if !here {
            blank(&mut lines[a..b]);
        }
    }
    lines.join("\n")
}

fn blank(ls: &mut [String]) {
    for l in ls {
        *l = " ".repeat(l.chars().count());
    }
}

/// 缩进正好是 `indent` 的行各开始一块；前面紧挨着的注释归后面的声明，收尾的括号归前面的声明。
fn chunks(lines: &[String], span: std::ops::Range<usize>, indent: usize) -> Vec<(usize, usize)> {
    let mut starts = Vec::new();
    let mut comment = None;
    for i in span.clone() {
        let l = &lines[i];
        let t = l.trim_start_matches(' ');
        if t.trim().is_empty() {
            continue;
        }
        if l.len() - t.len() > indent || t.starts_with(['}', ')', ']', '\\']) {
            comment = None;
        } else if t.starts_with("//") {
            comment.get_or_insert(i);
        } else {
            starts.push(comment.take().unwrap_or(i));
        }
    }
    starts.iter().enumerate().map(|(k, a)| (*a, starts.get(k + 1).copied().unwrap_or(span.end))).collect()
}

#[cfg(test)]
mod tests {
    use super::mend;

    const SRC: &str = "/// 说明\nfn a() -> I64 {\n    return (1\n}\n\nstrand S @1 {\n    keep n: I64 = 0\n\n    /// 坏的\n    fn b() {\n        set n = [1\n    }\n\n    fn c() -> I64 {\n        return n\n    }\n}\n\nconst k = 1\n";

    #[test]
    fn broken_parts_are_blanked_in_place() {
        let m = mend(SRC, false, None);
        assert!(x_syntax::parse_source(&m).file.is_some(), "{m}");
        assert_eq!(m.chars().count(), SRC.chars().count());
        assert!(!m.contains("fn a") && !m.contains("fn b") && !m.contains("坏的"));
        assert!(m.contains("fn c") && m.contains("keep n") && m.contains("const k"));
    }

    #[test]
    fn the_part_under_the_cursor_stays() {
        let m = mend(SRC, false, Some(10));
        assert!(!m.contains("fn a") && m.contains("fn b"), "{m}");
        let m = mend(SRC, false, Some(2));
        assert!(m.contains("fn a") && !m.contains("fn b"), "{m}");
    }
}
