//! 手册里的代码都要能用：`skills/` 是给大模型看的，`docs/` 是给人看的。
//!
//! 从 Markdown 里取出代码块，交给 `x` 检查。代码块的第一行写明它是什么：
//!
//! | 写法 | 要求 |
//! |---|---|
//! | ```` ```x ```` | 一个完整的文件：没有错误和警告，格式整齐，能降级 |
//! | ```` ```x 语句 ```` | 函数体里的几行，检查时外面包一个函数；允许有没用到的名字 |
//! | ```` ```x 错误 X0301 ```` | 错误的写法：正好报出这些诊断码 |
//! | ```` ```x 包名/文件.x ````、```` ```pack 包名/x.pack ```` | 同一篇里同一个包名的合成一个包：没有错误和警告，格式整齐，能降级，测试通过 |
//!
//! 别的代码块（`text`、`powershell` 等）不检查。
//!
//! 另外核对关键字、标准库和内置方法的名字有没有写漏，链接的文件在不在。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[path = "explain/example.rs"]
mod examples;

struct Block {
    /// 代码块第一行在文档里的行号。
    line: usize,
    info: String,
    text: String,
}

fn blocks(doc: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut open = false;
    for (i, line) in doc.lines().enumerate() {
        match (line.strip_prefix("```"), open) {
            (Some(info), false) => {
                out.push(Block { line: i + 2, info: info.trim().to_string(), text: String::new() });
                open = true;
            }
            (Some(_), true) => open = false,
            (None, true) => {
                let b = out.last_mut().expect("刚放进去");
                b.text.push_str(line);
                b.text.push('\n');
            }
            (None, false) => {}
        }
    }
    assert!(!open, "代码块没有结束");
    out
}

/// 把函数体里的几行包成一个文件；开头的 `use` 提到外面。
fn wrap(text: &str) -> String {
    let (uses, body): (Vec<&str>, Vec<&str>) = text.lines().partition(|l| l.starts_with("use "));
    let mut out: String = uses.iter().map(|l| format!("{l}\n")).collect();
    out.push_str("fn demo() {\n");
    for l in body {
        out.push_str(&if l.is_empty() { "\n".to_string() } else { format!("    {l}\n") });
    }
    out.push_str("}\n");
    out
}

fn x(args: &[&str], dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_x")).args(args).current_dir(dir).output().expect("能运行 x")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// 一行 JSON 诊断里的文件和诊断码。
fn diag(line: &str) -> Option<(&str, &str)> {
    let after = |key: &str| line.split_once(key).and_then(|(_, r)| r.split_once('"')).map(|(v, _)| v);
    Some((after("\"file\":\"")?, after("\"code\":\"")?))
}

fn docs(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).expect("手册目录存在") {
        let p = e.expect("能读目录").path();
        if p.is_dir() {
            docs(&p, out);
        } else if p.extension().is_some_and(|e| e == "md") {
            out.push(p);
        }
    }
}

#[test]
fn code_in_manuals_is_valid() {
    // 诊断手册的 X0034 示例需要与 x check 相同的解析栈。
    std::thread::Builder::new().stack_size(256 << 20).spawn(check_manuals).unwrap().join().unwrap();
}

fn check_manuals() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tmp = std::env::temp_dir().join(format!("x_manuals_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let (good, body, bad) = (tmp.join("good"), tmp.join("body"), tmp.join("bad"));
    for d in [&good, &body, &bad] {
        fs::create_dir_all(d).expect("能建目录");
    }
    let mut files = Vec::new();
    docs(&root.join("skills"), &mut files);
    docs(&root.join("docs"), &mut files);
    files.sort();

    let mut problems: Vec<String> = Vec::new();
    // 临时文件名 → 文档里的位置、要报的诊断码。
    let mut places: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    let mut packs: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut count = 0;
    for (n, path) in files.iter().enumerate() {
        let shown = path.strip_prefix(&root).expect("在仓库里").display().to_string().replace('\\', "/");
        for b in blocks(&fs::read_to_string(path).expect("能读手册").replace('\r', "")) {
            let mut words = b.info.split_whitespace();
            let lang = words.next().unwrap_or("");
            if lang != "x" && lang != "pack" {
                continue;
            }
            count += 1;
            let place = format!("{shown}:{}", b.line);
            let name = format!("d{n}_l{}.x", b.line);
            let rest: Vec<&str> = words.collect();
            if shown.starts_with("docs/errors/") {
                let (code, wrong) = match rest.as_slice() {
                    [] => ("", false),
                    ["error", code] => (*code, true),
                    ["weave", code @ ("X0820" | "X0821")] => (*code, false),
                    _ => panic!("{place}: 未知的诊断示例说明 {}", b.info),
                };
                examples::example(&tmp.join("errors").join(name), code, &b.text, wrong);
                continue;
            }
            let (dir, codes, content) = match rest.as_slice() {
                [] if lang == "x" => (&good, vec![], b.text),
                ["语句"] => (&body, vec![], wrap(&b.text)),
                ["错误", codes @ ..] if !codes.is_empty() => (&bad, codes.iter().map(|c| c.to_string()).collect(), b.text),
                [file] if file.contains('/') => {
                    let to = tmp.join(format!("packs/{n}")).join(file);
                    fs::create_dir_all(to.parent().expect("有目录")).expect("能建目录");
                    if to.exists() {
                        problems.push(format!("{place}: {file} 写了两次"));
                    }
                    fs::write(&to, b.text).expect("能写文件");
                    let pack = file.split('/').next().expect("有包名");
                    packs.entry(tmp.join(format!("packs/{n}")).join(pack)).or_insert(place);
                    continue;
                }
                _ => {
                    problems.push(format!("{place}: 看不懂代码块的说明 `{}`", b.info));
                    continue;
                }
            };
            fs::write(dir.join(&name), content).expect("能写文件");
            places.insert(name, (place, codes));
        }
    }
    assert!(count > 0, "没有找到代码块");

    // 诊断：每个文件报了哪些码。
    for dir in [&good, &body, &bad] {
        let mut got: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        let out = text(&x(&["check", ".", "--json"], dir));
        for l in out.lines() {
            if let Some((f, c)) = diag(l) {
                got.entry(f.rsplit(['/', '\\']).next().expect("有文件名").to_string()).or_default().push((c.to_string(), l.to_string()));
            }
        }
        for e in fs::read_dir(dir).expect("能读目录") {
            let name = e.expect("能读目录").file_name().to_string_lossy().into_owned();
            let Some((place, want)) = places.get(&name) else { continue };
            let mut diags = got.remove(&name).unwrap_or_default();
            if dir == &body {
                diags.retain(|(c, _)| c != "X0174");
            }
            let mut have: Vec<&str> = diags.iter().map(|(c, _)| c.as_str()).collect();
            have.sort_unstable();
            have.dedup();
            let mut want: Vec<&str> = want.iter().map(String::as_str).collect();
            want.sort_unstable();
            if have != want {
                let lines: String = diags.iter().map(|(_, l)| format!("\n    {l}")).collect();
                problems.push(format!("{place}: 应当报 {want:?}，实际报 {have:?}{lines}"));
            }
        }
    }
    // 格式、降级。
    let named = |out: String| places.iter().fold(out, |s, (f, (p, _))| s.replace(f.as_str(), p));
    for dir in [&good, &body] {
        let o = x(&["fmt", "--check", "."], dir);
        if !o.status.success() {
            problems.push(format!("格式不整齐：\n{}", named(text(&o))));
        }
    }
    let o = x(&["lower", "."], &good);
    if !o.status.success() {
        let lines: String = named(text(&o)).lines().filter(|l| l.contains(": error ")).map(|l| format!("\n    {l}")).collect();
        problems.push(format!("不能降级：{lines}"));
    }
    for (dir, place) in &packs {
        for args in [&["check", "."][..], &["fmt", "--check", "."], &["lower", "."], &["test", "."]] {
            let o = x(args, dir);
            let shown = text(&o);
            if !o.status.success() || (args[0] == "check" && shown.contains(": warning ")) {
                let shown: String = shown.lines().filter(|l| args[0] != "lower" || l.contains(": error ")).map(|l| format!("\n    {l}")).collect();
                problems.push(format!("{place} 起的包 {}：x {} 不通过{shown}", dir.file_name().expect("有名字").to_string_lossy(), args.join(" ")));
            }
        }
    }
    let _ = fs::remove_dir_all(&tmp);
    assert!(problems.is_empty(), "{} 处不对：\n{}", problems.len(), problems.join("\n"));
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}")).replace("\r\n", "\n")
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// 行内代码 `…` 的内容，不含代码块里的。
fn code_spans(doc: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in doc.lines() {
        if line.starts_with("```") {
            fenced = !fenced;
        } else if !fenced {
            out.extend(line.split('`').skip(1).step_by(2).map(str::to_string));
        }
    }
    out
}

/// 手册里提到的名字：行内代码里的每个词。
fn names(doc: &str) -> Vec<String> {
    code_spans(doc).iter().flat_map(|s| s.split(|c| !is_word(c)).map(str::to_string).collect::<Vec<_>>()).collect()
}

/// 中文和英文手册的速查表。
const REFERENCES: [&str; 2] = ["docs/manual/11-reference.md", "docs/manual/en/11-reference.md"];

/// 关键字改了，几份手册都要跟着改。
#[test]
fn keywords_in_manuals_are_current() {
    let mut want: Vec<&str> = x_syntax::token::Kw::ALL.to_vec();
    want.sort_unstable();

    for (path, title) in [(REFERENCES[0], "## 关键字"), (REFERENCES[1], "## Keywords")] {
        let manual = read(path);
        let part = manual.split(title).nth(1).and_then(|s| s.split("\n## ").next()).expect("手册有关键字一节");
        let mut got = code_spans(part);
        got.sort_unstable();
        assert_eq!(got, want, "{path} 的关键字");
    }

    let skill = read("skills/x-lang/SKILL.md");
    let line = skill.lines().find(|l| l.contains("是关键字，不能当名字")).expect("skill 有关键字一行");
    let list = code_spans(line).into_iter().next().unwrap_or_default();
    let mut got: Vec<&str> = list.split(' ').collect();
    got.sort_unstable();
    assert_eq!(got, want, "skills/x-lang/SKILL.md 的关键字");
}

/// 标准库的公开名字、内置方法都要提到：没提到的，大模型会当它不存在。
#[test]
fn library_names_in_manuals_are_complete() {
    let mut skill = Vec::new();
    docs(&root().join("skills"), &mut skill);
    let skill: Vec<String> = skill.iter().flat_map(|p| names(&fs::read_to_string(p).expect("能读"))).collect();
    let manuals = REFERENCES.map(|path| (path, names(&read(path))));
    let mut missing = Vec::new();

    let mut dir: Vec<PathBuf> = fs::read_dir(root().join("std/x")).expect("std/x").map(|e| e.expect("能列出").path()).collect();
    dir.sort();
    for f in dir.iter().filter(|f| f.extension().is_some_and(|e| e == "x")) {
        let module = f.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        for line in fs::read_to_string(f).expect("能读").lines() {
            let Some(rest) = line.strip_prefix("pub ") else { continue };
            let rest = rest.strip_prefix("native ").unwrap_or(rest);
            // `fn (r: Request) ...` 和 `fn Request.get(...)` 跟着类型写在正文里，不逐个核对。
            let Some((kind, rest)) = rest.split_once(' ') else { continue };
            let name: String = rest.chars().take_while(|c| is_word(*c)).collect();
            if name.is_empty() || rest[name.len()..].starts_with('.') {
                continue;
            }
            if !skill.contains(&name) {
                missing.push(format!("skills/x-lang：std.{module} 的 {name}"));
            }
            for (path, manual) in &manuals {
                if matches!(kind, "fn" | "const") && !manual.contains(&name) {
                    missing.push(format!("{path}：std.{module} 的 {name}"));
                }
            }
        }
    }

    let types = read("spec/types.md");
    let builtin = types.split("## 附录 A").nth(1).expect("types.md 有附录 A");
    for span in code_spans(builtin).iter().filter(|s| s.contains('(') && s.starts_with(|c: char| c.is_ascii_lowercase())) {
        let name: String = span.chars().take_while(|c| is_word(*c)).collect();
        for (doc, found) in std::iter::once(("skills/x-lang", &skill)).chain(manuals.iter().map(|(p, m)| (*p, m))) {
            if !found.contains(&name) {
                missing.push(format!("{doc}：内置方法 {name}"));
            }
        }
    }
    assert!(missing.is_empty(), "手册漏写了：\n{}", missing.join("\n"));
}

/// 英文手册和中文手册一篇对一篇：标题、代码块、表格和列表的行数一样。中文改了、英文漏改时在这里发现。
#[test]
fn english_manual_matches_chinese() {
    let shape = |path: &str| {
        let doc = read(path);
        let kinds: Vec<String> = blocks(&doc).into_iter().map(|b| b.info).collect();
        let (mut fenced, mut heads, mut rows, mut items) = (false, Vec::new(), 0, 0);
        for l in doc.lines() {
            if l.starts_with("```") {
                fenced = !fenced;
            } else if !fenced {
                match l.split(' ').next().unwrap_or("") {
                    h if h.starts_with('#') => heads.push(h.len()),
                    "|" => rows += 1,
                    "-" => items += 1,
                    _ => {}
                }
            }
        }
        (heads, kinds, format!("表格 {rows} 行，列表 {items} 项"))
    };
    let list = |dir: &str| {
        let mut out: Vec<String> = fs::read_dir(root().join(dir))
            .expect("手册目录存在")
            .map(|e| e.expect("能列出").file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".md"))
            .collect();
        out.sort();
        out
    };
    let files = list("docs/manual");
    assert_eq!(files, list("docs/manual/en"), "中文和英文手册的文件");
    for f in files {
        assert_eq!(shape(&format!("docs/manual/{f}")), shape(&format!("docs/manual/en/{f}")), "{f}：左边是中文，右边是英文");
    }
}

/// 链接到的文件都在。
#[test]
fn links_in_manuals_exist() {
    let mut files = Vec::new();
    docs(&root().join("skills"), &mut files);
    docs(&root().join("docs"), &mut files);
    let mut bad = Vec::new();
    for f in &files {
        let mut fenced = false;
        for (i, line) in fs::read_to_string(f).expect("能读").lines().enumerate() {
            if line.starts_with("```") {
                fenced = !fenced;
            }
            if fenced {
                continue;
            }
            // 行内代码里的 `](` 不是链接；链接的文字可以是行内代码。
            for part in line.split("](").skip(1) {
                let target = part.split(')').next().unwrap_or_default().split('#').next().unwrap_or_default();
                let file_like = target.ends_with(".md") || target.ends_with(".x");
                if file_like && !target.contains("://") && !f.parent().expect("有上级目录").join(target).exists() {
                    bad.push(format!("{}:{}：{target}", f.display(), i + 1));
                }
            }
        }
    }
    assert!(bad.is_empty(), "链接的文件不存在：\n{}", bad.join("\n"));
}
