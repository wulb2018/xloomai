//! 用例运行器：`x cases`。用例格式见 tests/README.md。
//!
//! 单文件用例：文件开头的注释行写明期望：
//!
//! ```text
//! // case: 一句话说明
//! // stage: syntax
//! // expect: ok
//! // expect: error X0012 @ 5
//! ```
//!
//! 阶段 `lower`：检查没有错误时再降级成 XIR，生成的单元要通过校验（降级不支持的写法报 X1101）。
//!
//! `.xir` 文件也是单文件用例，阶段是 `xir`（可以不写）：读入并校验 XIR（spec/xir.md）。
//! 期望 `ok` 的 XIR 用例还要能原样打印：打印后再读入，没有错误，再打印的结果相同。
//!
//! 包用例：一个目录里有 `x.pack`，并且 `x.pack` 开头写了 `// case:`，整个目录算一个用例。
//! 目录里每个 `.x` 文件（以及 `x.pack` 自己）各自用 `// expect: error ...` 写明自己这个文件里期望的错误；
//! 没写的文件期望没有错误。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use x_syntax::Diag;

use crate::{display, read};

/// 目前已实现的阶段。其他阶段的用例会被跳过，等实现后自动生效。
///
/// - `syntax`：只做词法、布局和语法分析；
/// - `names`：再加上包、模块、`use` 和名字解析（spec/modules.md）；
/// - `types`：再加上类型与效应检查（spec/types.md）；
/// - `lower`：检查没有错误时，再降级成 XIR（spec/xir.md 第 12 节），生成的每个单元都要通过校验、能原样打印；
/// - `fmt`：整理格式（spec/format.md），只用于单文件用例。
///
/// 旧写法 `sema` 指完整的语义分析，等同于 `types`。
const STAGES: &[&str] = &["syntax", "names", "types", "lower", "fmt"];

fn level(stage: &str) -> x_sema::Level {
    if stage == "names" {
        x_sema::Level::Names
    } else {
        x_sema::Level::Types
    }
}

#[derive(Debug, PartialEq)]
struct Expected {
    code: String,
    line: Option<u32>,
}

#[derive(Default)]
struct Header {
    has_case: bool,
    stage: Option<String>,
    ok: bool,
    errors: Vec<Expected>,
}

fn parse_header(src: &str) -> Result<Header, String> {
    let mut h = Header::default();
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    for raw in src.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let Some(body) = line.strip_prefix("//") else { break };
        if body.starts_with('/') {
            continue;
        }
        let body = body.trim();
        let Some((key, value)) = body.split_once(':') else { continue };
        let value = value.trim();
        match key.trim() {
            "case" => h.has_case = true,
            "stage" => h.stage = Some(value.to_string()),
            "expect" => {
                if value == "ok" {
                    h.ok = true;
                } else if let Some((rest, warning)) = value.strip_prefix("error").map(|r| (r, false)).or_else(|| value.strip_prefix("warning").map(|r| (r, true))) {
                    let rest = rest.trim();
                    let (code, line) = match rest.split_once('@') {
                        Some((c, l)) => {
                            let l = l.trim().parse::<u32>().map_err(|_| format!("the line number in `expect: {value}` is not an integer"))?;
                            (c.trim(), Some(l))
                        }
                        None => (rest, None),
                    };
                    let valid = code.len() == 5 && code.starts_with('X') && code[1..].chars().all(|c| c.is_ascii_digit());
                    if !valid {
                        return Err(format!("the error code in `expect: {value}` is malformed; write X followed by 4 digits"));
                    }
                    if x_syntax::diag::WARNINGS.contains(&code) != warning {
                        let (is, want) = if warning { ("an error", "error") } else { ("a warning", "warning") };
                        return Err(format!("`expect: {value}`: {code} is {is}, so write `expect: {want} {code}`"));
                    }
                    h.errors.push(Expected { code: code.to_string(), line });
                } else {
                    return Err(format!("cannot read `expect: {value}`; write `ok`, `error XNNNN [@ line]` or `warning XNNNN [@ line]`"));
                }
            }
            _ => {}
        }
    }
    Ok(h)
}

enum Outcome {
    Pass,
    Skip(String),
    Fail(Vec<String>),
}

/// 比较期望和实际的诊断，返回不一致之处。
fn compare(expected: &[Expected], diags: &[Diag]) -> Vec<String> {
    let mut problems = Vec::new();
    for e in expected {
        let found = diags.iter().any(|d| d.code == e.code && e.line.map_or(true, |l| d.line == l));
        if !found {
            match e.line {
                Some(l) => problems.push(format!("expected {} on line {l}, but it was not reported", e.code)),
                None => problems.push(format!("expected {}, but it was not reported", e.code)),
            }
        }
    }
    for d in diags {
        if !expected.iter().any(|e| e.code == d.code) {
            problems.push(format!("unexpected diagnostic {}:{}: {} {}", d.line, d.col, d.code, d.message));
        }
    }
    if !problems.is_empty() && !diags.is_empty() {
        problems.push("actual diagnostics:".into());
        for d in diags {
            problems.push(format!("  {}:{}: {} {}", d.line, d.col, d.code, d.message));
        }
    }
    problems
}

fn stage_of(h: &Header) -> Result<String, Outcome> {
    let mut stage = h.stage.clone().unwrap_or_else(|| "syntax".into());
    if stage == "sema" {
        stage = "types".into();
    }
    if STAGES.contains(&stage.as_str()) {
        Ok(stage)
    } else {
        Err(Outcome::Skip(format!("stage `{stage}` is not implemented yet")))
    }
}

fn run_file_case(path: &Path) -> Outcome {
    let src = match read(path) {
        Ok(s) => s,
        Err(e) => return Outcome::Fail(vec![e]),
    };
    let h = match parse_header(&src) {
        Ok(h) => h,
        Err(e) => return Outcome::Fail(vec![format!("the case header is malformed: {e}")]),
    };
    if !h.has_case {
        return Outcome::Fail(vec!["the case header is malformed: `// case: description` is missing".into()]);
    }
    if h.ok == !h.errors.is_empty() {
        return Outcome::Fail(vec![if h.ok {
            "the case header is malformed: `expect: ok` and `expect: error` cannot be used together".into()
        } else {
            "the case header is malformed: `// expect: ...` is missing".into()
        }]);
    }
    if path.extension().is_some_and(|e| e == "xir") {
        return run_xir_case(&h, &src);
    }
    let stage = match stage_of(&h) {
        Ok(s) => s,
        Err(o) => return o,
    };
    if stage == "fmt" {
        return run_fmt_case(path, &h, &src);
    }
    let mut extra = Vec::new();
    let diags = if stage == "syntax" {
        // 文件名以 `_test.x` 结尾的用例按测试文件分析。
        x_syntax::parse_file(&display(path), &src).diags
    } else if stage == "lower" {
        let name = path.to_string_lossy().into_owned();
        match lower_diags(&name) {
            Err(e) => return Outcome::Fail(vec![e]),
            Ok((ds, problems)) => {
                extra = problems;
                let abs = x_sema::abs_path(path);
                ds.into_iter().filter(|(p, _)| *p == abs).map(|(_, d)| d).collect()
            }
        }
    } else {
        let name = path.to_string_lossy().into_owned();
        match x_sema::check_paths_at(&[&name], level(&stage)) {
            Err(e) => return Outcome::Fail(vec![e]),
            Ok(r) => {
                let abs = x_sema::abs_path(path);
                r.diags.into_iter().filter(|fd| fd.path == abs).map(|fd| fd.diag).collect()
            }
        }
    };
    let mut problems = compare(&h.errors, &diags);
    problems.extend(extra);
    if problems.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Fail(problems)
    }
}

/// `lower` 阶段：先做完整的检查，没有错误时再降级。返回各文件的诊断（检查的，或者降级的 X1101），
/// 以及生成的 XIR 的问题（没有通过校验、打印后再读入不一致：这些是降级的缺陷）。
/// 各文件的诊断，以及生成的 XIR 的问题。
type LowerResult = (Vec<(PathBuf, Diag)>, Vec<String>);

fn lower_diags(name: &str) -> Result<LowerResult, String> {
    let mut p = x_sema::load_program(&[name])?;
    if let Some(e) = p.report.io_errors.first() {
        return Err(e.clone());
    }
    let mut out: Vec<(PathBuf, Diag)> = std::mem::take(&mut p.report.diags).into_iter().map(|fd| (fd.path, fd.diag)).collect();
    let mut problems = Vec::new();
    if out.iter().any(|(_, d)| !d.is_warning()) {
        return Ok((out, problems));
    }
    // 命令行默认的 0.2 和旧版 0.1 都降级一遍，生成的单元都要通过校验；诊断取 0.2 的（两个版本的诊断相同）。
    for (k, v) in [x_xir::Version::V0_2, x_xir::Version::V0_1].into_iter().enumerate() {
        let l = x_lower::lower_with(&p, x_lower::Options { xir: v, ..Default::default() });
        let tag = v.text();
        if k == 0 {
            for (f, d) in l.diags {
                out.push((p.world.files[f].path.clone(), d));
            }
        }
        for (u, ds) in &l.invalid {
            for d in ds {
                problems.push(format!("the lowered unit {u} (xir {tag}) does not pass the XIR check: {} {}", d.code, d.message));
            }
        }
        for u in &l.units {
            let first = x_xir::print(u);
            let (again, more) = x_xir::check(&first);
            if let Some(d) = more.first() {
                problems.push(format!("the lowered unit {} (xir {tag}) fails when it is printed and read again: {}:{}: {} {}", u.name, d.line, d.col, d.code, d.message));
            } else if x_xir::print(&again) != first {
                problems.push(format!("the lowered unit {} (xir {tag}) differs when it is printed, read and printed again", u.name));
            }
        }
    }
    Ok((out, problems))
}

/// `fmt` 阶段。期望 `ok`：整理的结果等于同名的 `.fmt` 文件（`001-a.x` 对应 `001-a.x.fmt`），没有这个文件时
/// 等于用例自己；把结果再整理一次，不再变化。比较时不区分 CRLF 和 LF，因为 git 检出时可能换掉它们。
fn run_fmt_case(path: &Path, h: &Header, src: &str) -> Outcome {
    let out = match x_fmt::format(src) {
        Ok(s) => s,
        Err(x_fmt::Error::Internal(e)) => return Outcome::Fail(vec![format!("bug in the formatter: {e}")]),
        Err(x_fmt::Error::Source(diags)) => {
            let problems = compare(&h.errors, &diags);
            return if problems.is_empty() { Outcome::Pass } else { Outcome::Fail(problems) };
        }
    };
    if !h.ok {
        return Outcome::Fail(vec!["formatting should have failed, but it succeeded".into()]);
    }
    let mut want_path = path.as_os_str().to_owned();
    want_path.push(".fmt");
    let want_path = PathBuf::from(want_path);
    let want = if want_path.is_file() {
        match read(&want_path) {
            Ok(s) => s,
            Err(e) => return Outcome::Fail(vec![e]),
        }
    } else {
        src.to_string()
    };
    let (got, want) = (out.replace("\r\n", "\n"), want.replace("\r\n", "\n"));
    let mut problems = Vec::new();
    if got != want {
        let (mut g, mut w) = (got.split('\n'), want.split('\n'));
        let mut line = 1;
        loop {
            let (a, b) = (g.next(), w.next());
            if a != b {
                let show = |s: Option<&str>| s.map_or("(the file ends here)".to_string(), |s| format!("`{s}`"));
                problems.push(format!("the formatted text differs from the expected one from line {line} on"));
                problems.push(format!("  expected: {}", show(b)));
                problems.push(format!("  actual: {}", show(a)));
                break;
            }
            line += 1;
        }
    }
    match x_fmt::format(&out) {
        Ok(again) if again == out => {}
        Ok(_) => problems.push("formatting the result again changes it".into()),
        Err(_) => problems.push("the formatter cannot format its own result".into()),
    }
    if problems.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Fail(problems)
    }
}

fn run_xir_case(h: &Header, src: &str) -> Outcome {
    if let Some(s) = h.stage.as_deref().filter(|s| *s != "xir") {
        return Outcome::Fail(vec![format!("the case header is malformed: the stage of a .xir case can only be `xir`, this is `{s}`")]);
    }
    let (unit, diags) = x_xir::check(src);
    let mut problems = compare(&h.errors, &diags);
    if problems.is_empty() && h.ok {
        let first = x_xir::print(&unit);
        let (again, more) = x_xir::check(&first);
        if let Some(d) = more.first() {
            problems.push(format!("the printed result fails when it is read again: {}:{}: {} {}", d.line, d.col, d.code, d.message));
        } else if x_xir::print(&again) != first {
            problems.push("printing the result after reading it again gives different text".into());
        }
    }
    if problems.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Fail(problems)
    }
}

/// 目录里的全部 `.x` 文件和 `x.pack`（递归，排序）。
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            files_under(&p, out);
        } else if p.extension().is_some_and(|e| e == "x") || p.file_name().is_some_and(|n| n == "x.pack") {
            out.push(p);
        }
    }
}

fn run_pack_case(dir: &Path) -> Outcome {
    let pack = dir.join("x.pack");
    let root = match read(&pack).and_then(|s| parse_header(&s)) {
        Ok(h) => h,
        Err(e) => return Outcome::Fail(vec![format!("the case header of x.pack is malformed: {e}")]),
    };
    let mut files = Vec::new();
    files_under(dir, &mut files);
    let mut expected: Vec<(PathBuf, Vec<Expected>)> = Vec::new();
    for f in &files {
        let h = match read(f).and_then(|s| parse_header(&s)) {
            Ok(h) => h,
            Err(e) => return Outcome::Fail(vec![format!("{}: the case header is malformed: {e}", rel(dir, f))]),
        };
        if f != &pack && (h.ok || h.has_case) {
            return Outcome::Fail(vec![format!(
                "{}: `case:` and `expect: ok` only go in x.pack; other files only have `expect: error`",
                rel(dir, f)
            )]);
        }
        expected.push((f.clone(), h.errors));
    }
    let any_error = expected.iter().any(|(_, e)| !e.is_empty());
    if root.ok == any_error {
        return Outcome::Fail(vec![if root.ok {
            "the case header is malformed: there is `expect: ok`, but a file has `expect: error`".into()
        } else {
            "the case header is malformed: write `// expect: ok` in x.pack, or `// expect: error ...` in one of the files".into()
        }]);
    }
    let stage = match stage_of(&root) {
        Ok(s) => s,
        Err(o) => return o,
    };
    if stage == "fmt" {
        return Outcome::Fail(vec!["the case header is malformed: stage `fmt` only works for single-file cases".into()]);
    }
    let mut actual: HashMap<PathBuf, Vec<Diag>> = HashMap::new();
    let mut problems = Vec::new();
    if stage == "lower" {
        let name = dir.to_string_lossy().into_owned();
        match lower_diags(&name) {
            Err(e) => return Outcome::Fail(vec![e]),
            Ok((ds, ps)) => {
                problems = ps;
                for (p, d) in ds {
                    actual.entry(p).or_default().push(d);
                }
            }
        }
    } else if stage == "syntax" {
        for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == "x")) {
            match read(f) {
                Ok(src) => {
                    actual.insert(x_sema::abs_path(f), x_syntax::parse_file(&display(f), &src).diags);
                }
                Err(e) => return Outcome::Fail(vec![e]),
            }
        }
    } else {
        let name = dir.to_string_lossy().into_owned();
        match x_sema::check_paths_at(&[&name], level(&stage)) {
            Err(e) => return Outcome::Fail(vec![e]),
            Ok(r) => {
                if let Some(e) = r.io_errors.first() {
                    return Outcome::Fail(vec![e.clone()]);
                }
                for fd in r.diags {
                    actual.entry(fd.path).or_default().push(fd.diag);
                }
            }
        }
    }
    for (f, exp) in &expected {
        let got = actual.remove(&x_sema::abs_path(f)).unwrap_or_default();
        for p in compare(exp, &got) {
            problems.push(format!("{}: {p}", rel(dir, f)));
        }
    }
    if problems.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Fail(problems)
    }
}

fn rel(dir: &Path, f: &Path) -> String {
    display(f.strip_prefix(dir).unwrap_or(f))
}

/// 目录里有 `x.pack`，并且它开头写了 `// case:`：这是一个包用例。
fn is_pack_case(dir: &Path) -> bool {
    read(&dir.join("x.pack")).ok().and_then(|s| parse_header(&s).ok()).is_some_and(|h| h.has_case)
}

enum Case {
    File(PathBuf),
    Pack(PathBuf),
}

impl Case {
    fn path(&self) -> &Path {
        match self {
            Case::File(p) | Case::Pack(p) => p,
        }
    }
}

fn collect_cases(paths: &[&str]) -> Result<Vec<Case>, String> {
    fn walk(dir: &Path, out: &mut Vec<Case>) -> Result<(), String> {
        if is_pack_case(dir) {
            out.push(Case::Pack(dir.to_path_buf()));
            return Ok(());
        }
        let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: cannot read the directory: {e}", dir.display()))?;
        for entry in rd {
            let p = entry.map_err(|e| e.to_string())?.path();
            if p.is_dir() {
                walk(&p, out)?;
            } else if p.extension().is_some_and(|e| e == "x" || e == "xir") {
                out.push(Case::File(p));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    for p in paths {
        let path = Path::new(p);
        if path.is_dir() {
            walk(path, &mut out)?;
        } else if path.is_file() {
            out.push(Case::File(path.to_path_buf()));
        } else {
            return Err(format!("{p}: no such file or directory"));
        }
    }
    out.sort_by(|a, b| a.path().cmp(b.path()));
    Ok(out)
}

pub fn run(paths: &[&str]) -> ExitCode {
    let cases = match collect_cases(paths) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let (mut pass, mut fail, mut skip) = (0, 0, 0);
    for c in &cases {
        let (name, outcome) = match c {
            Case::File(p) => (display(p), run_file_case(p)),
            Case::Pack(d) => (format!("{}/ (package case)", display(d)), run_pack_case(d)),
        };
        match outcome {
            Outcome::Pass => {
                pass += 1;
                println!("PASS {name}");
            }
            Outcome::Skip(why) => {
                skip += 1;
                println!("SKIP {name} ({why})");
            }
            Outcome::Fail(problems) => {
                fail += 1;
                println!("FAIL {name}");
                for p in problems {
                    println!("     {p}");
                }
            }
        }
    }
    println!("\n{}: {pass} passed, {fail} failed, {skip} skipped", crate::many(cases.len(), "case"));
    if fail == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
