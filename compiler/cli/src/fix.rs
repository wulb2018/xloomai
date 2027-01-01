//! `x check --fix`：把诊断里能机械套用的改法直接写回文件，改到没有可改的为止。
//!
//! 只套用有把握的：猜名字的（`did you mean`）不套用，猜错了会变成另一个意思。

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use x_syntax::{Diag, Fix};

/// 改过的一行。
pub struct Applied {
    pub file: String,
    pub line: u32,
    pub code: &'static str,
    /// 改好以后的这一行，去掉两边的空白。
    pub text: String,
}

/// 改掉一个错误后常常露出下一个，所以要一轮一轮来；每一轮都重新检查。
const ROUNDS: usize = 50;

pub fn apply(paths: &[&str]) -> Result<Vec<Applied>, String> {
    let roots: Vec<PathBuf> = paths.iter().map(|p| x_sema::abs_path(Path::new(p))).collect();
    let mut done: Vec<Applied> = Vec::new();
    // 套用过的不再套用：改了还报同一条，说明这个改法没有用。
    let mut seen: HashSet<(PathBuf, u32, u32, &'static str, String)> = HashSet::new();
    for _ in 0..ROUNDS {
        let report = x_sema::check_paths(paths)?;
        let mut files: BTreeMap<PathBuf, (String, Vec<(Diag, Fix)>)> = BTreeMap::new();
        for d in report.diags {
            // 只改命令行给出的文件：依赖和标准库里的不动。
            let Some(fix) = d.diag.fix.clone().filter(|_| !d.diag.is_guess() && roots.iter().any(|r| d.path.starts_with(r))) else { continue };
            if seen.insert((d.path.clone(), fix.line, fix.col, d.diag.code, fix.replace.clone())) {
                files.entry(d.path).or_insert_with(|| (d.file, Vec::new())).1.push((d.diag, fix));
            }
        }
        if files.is_empty() {
            break;
        }
        for (path, (file, fixes)) in files {
            let bytes = fs::read(&path).map_err(|e| format!("{file}: cannot read: {e}"))?;
            let text = String::from_utf8(bytes).map_err(|_| format!("{file}: not valid UTF-8 text"))?;
            let (new, lines) = edit(&text, fixes);
            fs::write(&path, new).map_err(|e| format!("{file}: cannot write: {e}"))?;
            done.extend(lines.into_iter().map(|(line, code, text)| Applied { file: file.clone(), line, code, text }));
        }
    }
    Ok(done)
}

/// 从后往前改，前面的位置不会跟着变；重叠的留到下一轮。换行符和文件开头的 BOM 保持原样。
fn edit(text: &str, mut fixes: Vec<(Diag, Fix)>) -> (String, Vec<(u32, &'static str, String)>) {
    let (bom, body) = match text.strip_prefix('\u{feff}') {
        Some(b) => ("\u{feff}", b),
        None => ("", text),
    };
    let mut lines: Vec<String> = body.split('\n').map(String::from).collect();
    fixes.sort_by_key(|(_, f)| std::cmp::Reverse((f.line, f.col)));
    let mut out: Vec<(u32, &'static str, String)> = Vec::new();
    let mut last = (0, 0);
    for (d, f) in fixes {
        let Some(line) = lines.get_mut(f.line as usize - 1) else { continue };
        let chars: Vec<char> = line.chars().collect();
        let (a, b) = (f.col as usize - 1, (f.col + f.len) as usize - 1);
        if b > chars.len() || (last.0 == f.line && b >= last.1) {
            continue;
        }
        *line = chars[..a].iter().copied().chain(f.replace.chars()).chain(chars[b..].iter().copied()).collect();
        let now = line.trim().to_string();
        match out.last_mut().filter(|(l, _, _)| *l == f.line) {
            Some(o) => o.2 = now,
            None => out.push((f.line, d.code, now)),
        }
        last = (f.line, a);
    }
    out.reverse();
    (format!("{bom}{}", lines.join("\n")), out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(src: &str) -> (String, usize) {
        let dir = std::env::temp_dir().join(format!("x_fix_{}_{}", std::process::id(), src.len()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.x");
        fs::write(&path, src).unwrap();
        let n = apply(&[path.to_str().unwrap()]).unwrap().len();
        let now = fs::read_to_string(&path).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        (now, n)
    }

    #[test]
    fn many_habits_at_once() {
        let src = "\u{feff}func f(xs: Vec[int]) -> int {\r\n    let mut n = 0;\r\n    for x in xs {\r\n        n += x;\r\n    }\r\n    return n;\r\n}\r\n";
        let want = "\u{feff}fn f(xs: List[I64]) -> I64 {\r\n    var n = 0\r\n    for x in xs {\r\n        set n = n + x\r\n    }\r\n    return n\r\n}\r\n";
        assert_eq!(fixed(src).0, want);
    }

    /// 猜的名字不改，没有错误的文件不动。
    #[test]
    fn guesses_are_left_alone() {
        for src in ["fn f() {\n    const total = 1\n    log(\"\\{totla}\")\n}\n", "fn f() {\n    log(\"a\")\n}\n"] {
            assert_eq!(fixed(src), (src.to_string(), 0));
        }
    }
}
