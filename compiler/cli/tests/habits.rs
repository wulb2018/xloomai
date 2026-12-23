//! 照别的语言的习惯写错时，第一条诊断要说出 X 里怎么写；给出的改法照着改，要真的改得好。
//!
//! 用例在 `habits/habits.txt`，格式写在那个文件的开头。

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use x_syntax::Diag;

/// 写在函数里的几行，前面有这些声明可以用。
const PRE: &str = "/// 点。
record P {
    x: I64
}

/// 颜色。
choice C {
    red
    blue
}

fn clampit(a: I64, b: I64) -> I64 {
    return a + b
}

fn use_c(c: C) -> P {
    log(\"\\{c}\")
    return P { x: 1 }
}

";

struct Case {
    name: String,
    code: String,
    /// 照着自动改法改到底，能通过。
    fixes: bool,
    hint: String,
    src: String,
}

fn cases() -> Vec<Case> {
    let text = include_str!("habits/habits.txt").replace('\r', "");
    let body = &text[text.find("\n== ").expect("没有用例") + 1..];
    body.split("\n== ")
        .map(|c| {
            let c = c.strip_prefix("== ").unwrap_or(c);
            let (head, rest) = c.split_once('\n').expect("只有标题");
            let (hint, code) = rest.split_once('\n').expect("没有代码");
            let mut head = head.split(' ');
            let name = head.next().unwrap().to_string();
            let code_no = head.next().expect("没有写诊断码").to_string();
            let code = code.trim_end();
            let src = match name.starts_with("f.") {
                true => format!("{PRE}fn go() {{\n{}}}\n", code.lines().map(|l| format!("    {l}\n")).collect::<String>()),
                false => format!("{code}\n"),
            };
            Case { name, code: code_no, fixes: head.next() == Some("改"), hint: hint.to_string(), src }
        })
        .collect()
}

fn check(path: &Path, src: &str) -> Option<Diag> {
    fs::write(path, src).unwrap();
    let r = x_sema::check_paths(&[path.to_str().unwrap()]).unwrap();
    r.diags.into_iter().map(|d| d.diag).next()
}

fn run(c: &Case, dir: &Path) -> Result<(), String> {
    let dir = dir.join(&c.name);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(if c.name.starts_with("t.s_test") { "a_test.x" } else { "a.x" });
    let first = check(&path, &c.src).ok_or("没有报错")?;
    if first.code != c.code {
        return Err(format!("应该先报 {}，报的是 {}: {}", c.code, first.code, first.message));
    }
    let hint = first.hint.clone().unwrap_or_default();
    if hint != c.hint {
        return Err(format!("提示不一样\n    应该是：{}\n    实际是：{hint}", c.hint));
    }
    if !c.fixes {
        return Ok(());
    }
    let (mut src, mut next) = (c.src.clone(), Some(first));
    for _ in 0..8 {
        let Some(d) = next else { return Ok(()) };
        let Some(f) = d.fix else { return Err(format!("改到一半没有改法了：{} {}\n{src}", d.code, d.message)) };
        let mut lines: Vec<String> = src.split('\n').map(String::from).collect();
        let line: Vec<char> = lines[f.line as usize - 1].chars().collect();
        let (a, b) = (f.col as usize - 1, (f.col + f.len) as usize - 1);
        lines[f.line as usize - 1] = line[..a].iter().chain(&f.replace.chars().collect::<Vec<_>>()).chain(&line[b..]).collect();
        src = lines.join("\n");
        next = check(&path, &src);
    }
    Err(format!("改了八次还没有好：\n{src}"))
}

#[test]
fn foreign_habits_say_how_to_write_it() {
    let dir = std::env::temp_dir().join(format!("x_habits_{}", std::process::id()));
    let cases = cases();
    let at = AtomicUsize::new(0);
    let bad: Vec<String> = std::thread::scope(|s| {
        let work = || {
            let mut bad = Vec::new();
            while let Some(c) = cases.get(at.fetch_add(1, Ordering::Relaxed)) {
                if let Err(e) = run(c, &dir) {
                    bad.push(format!("{}: {e}", c.name));
                }
            }
            bad
        };
        let all: Vec<_> = (0..4).map(|_| s.spawn(work)).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    let _ = fs::remove_dir_all(&dir);
    assert!(cases.len() > 170, "只读到 {} 段", cases.len());
    assert!(bad.is_empty(), "{} 段不对：\n{}", bad.len(), bad.join("\n"));
}
