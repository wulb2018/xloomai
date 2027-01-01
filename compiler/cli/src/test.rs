//! `x test`：单元测试（spec/testing.md 第 6 节）。
//!
//! 检查、工具说明的快照（6.1）；然后降级出测试单元（xir.md 第 14 节）和各根线，编译成镜像放进临时目录，
//! 每个测试启动一个测试宿主 `xtest` 的子进程（testing.md 第 8 节），读它最后一行的 JSON。
//! 通过以后再查 `act` 的撤销（5.1，undone.rs）。找不到 `xtest`、或者代码生成还不支持某个单元时，相应的测试报"跳过"。
//! 有跳过的测试时退出码是 1：没有运行的测试不能算通过（第 6 节）。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use crate::display;
use crate::json::{self, Json};
use crate::undone::{not_undone, order_matters, Acts};

const USAGE: &str = "usage: x test [path...] [-k text] [--json] [--update] [--timeout seconds]";

/// 测试里 `log` 的输出最多显示几行（testing.md 6.2）。
const MAX_LOGS: usize = 50;

struct Opts {
    paths: Vec<String>,
    filter: Option<String>,
    json: bool,
    update: bool,
    timeout: u64,
}

fn parse(args: &[String]) -> Option<Opts> {
    let mut o = Opts { paths: Vec::new(), filter: None, json: false, update: false, timeout: 10 };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-k" => o.filter = Some(it.next()?.clone()),
            "--json" => o.json = true,
            "--update" => o.update = true,
            // 真实时间的上限：由 `x test` 结束子进程（testing.md 第 8 节）。
            "--timeout" => o.timeout = it.next()?.parse::<u64>().ok().filter(|&s| s > 0)?,
            s if s.starts_with('-') => return None,
            s => o.paths.push(s.to_string()),
        }
    }
    if o.paths.is_empty() {
        o.paths.push(".".into());
    }
    Some(o)
}

/// 给的是文件时，测试它所在的模块：换成它的目录（testing.md 第 6 节）。
fn module_dirs(paths: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in paths {
        let path = Path::new(p);
        let dir = if path.is_file() {
            path.parent().filter(|d| !d.as_os_str().is_empty()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_else(|| ".".into())
        } else {
            p.clone()
        };
        if !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
}

/// 一个要运行的测试。
struct Case<'u> {
    unit: &'u x_xir::Unit,
    index: usize,
    desc: String,
    file: String,
    line: u32,
}

/// 一个测试的结果。
enum Outcome {
    Pass,
    Skip(String),
    Fail(Failure),
}

#[derive(Default)]
struct Failure {
    reason: String,
    message: Option<String>,
    /// `expect` 失败：编号和按显示顺序的值。
    expect: Option<(u64, Vec<Json>)>,
    logs: Vec<String>,
}

pub fn run(args: &[String]) -> ExitCode {
    let Some(o) = parse(args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let dirs = module_dirs(&o.paths);
    let refs: Vec<&str> = dirs.iter().map(|s| s.as_str()).collect();
    let p = match x_sema::load_program(&refs) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let mut errors = p.report.io_errors.len();
    for e in &p.report.io_errors {
        eprintln!("{e}");
    }
    // `--json` 时诊断也写到标准输出，每条一行，和 `x check --json` 相同（testing.md 6.2）。
    let show = |d: &x_syntax::Diag, file: &str| {
        if o.json {
            println!("{}", d.render_json(file));
        } else {
            eprintln!("{}", d.render(file));
        }
    };
    for fd in &p.report.diags {
        errors += usize::from(!fd.diag.is_warning());
        show(&fd.diag, &fd.file);
    }
    if errors == 0 {
        for fd in p.hidden_errors() {
            errors += 1;
            show(&fd.diag, &fd.file);
        }
    }
    if errors > 0 {
        eprintln!("the check found {}, so no tests were run", crate::many(errors, "error"));
        return ExitCode::from(2);
    }

    // 工具说明的快照（6.1）。
    let mut snap_diff = 0;
    for st in x_lower::tools::describe(&p).iter().filter(|s| s.tools > 0) {
        let dir = st.path.parent().unwrap_or(Path::new(".")).join("_snapshots");
        let file = dir.join(format!("{}.tools.json", st.name));
        let now = format!("{}\n", st.json);
        if o.update {
            let wrote = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, &now));
            if let Err(e) = wrote {
                eprintln!("{}: cannot write: {e}", display(&rel(&file)));
                return ExitCode::from(2);
            }
            if !o.json {
                println!("wrote {}", display(&rel(&file)));
            }
            continue;
        }
        let Ok(old) = std::fs::read_to_string(&file) else { continue };
        let old = old.replace("\r\n", "\n");
        if old.trim_end() == now.trim_end() {
            continue;
        }
        snap_diff += 1;
        let lines = diff(&old, &now);
        if o.json {
            let ls: Vec<String> = lines.iter().map(|l| esc(l)).collect();
            let text = format!("the tool descriptions differ from the snapshot:\n{}", lines.join("\n"));
            println!("{{\"snapshot\": {}, \"status\": \"differ\", \"diff\": [{}], \"text\": {}}}", esc(&display(&rel(&file))), ls.join(", "), esc(&text));
        } else {
            println!("SNAP {} differs from the current tool descriptions", display(&rel(&file)));
            for l in &lines {
                println!("  {l}");
            }
            println!("  to accept the new descriptions: x test --update");
        }
    }

    // 降级：被测模块的线、测试文件里的线、每个模块的测试单元。
    let l = x_lower::lower_with(&p, x_lower::Options { xir: x_xir::Version::V0_2, tests: true });
    let mut lerr = 0;
    for (f, d) in &l.diags {
        lerr += 1;
        show(d, &p.world.files[*f].disp);
    }
    for (u, ds) in &l.invalid {
        for d in ds {
            lerr += 1;
            show(d, &format!("<lowered {u}>"));
        }
    }
    if lerr > 0 {
        eprintln!("lowering found {}, so no tests were run", crate::many(lerr, "error"));
        return ExitCode::from(2);
    }
    let mut cases = Vec::new();
    for u in l.units.iter().filter(|u| u.test) {
        for (i, t) in u.tests.iter().enumerate() {
            if o.filter.as_ref().is_some_and(|k| !t.desc.contains(k.as_str())) {
                continue;
            }
            let (file, line, _) = split_at(&t.at);
            cases.push(Case { unit: u, index: i, desc: t.desc.clone(), file, line });
        }
    }

    if let (true, Some(k)) = (cases.is_empty(), &o.filter) {
        eprintln!("no test description contains \"{k}\", so nothing was run");
    }

    // 运行。
    let host = if cases.is_empty() { Err(String::new()) } else { Host::new(&p, &l) };
    let (mut pass, mut fail, mut skip) = (0, 0, 0);
    for c in &cases {
        let out = match &host {
            Err(why) => Outcome::Skip(why.clone()),
            Ok(h) => h.check(c, o.timeout, &l.acts),
        };
        match &out {
            Outcome::Pass => pass += 1,
            Outcome::Skip(_) => skip += 1,
            Outcome::Fail(_) => fail += 1,
        }
        report(c, &out, o.json);
    }
    if let Ok(h) = &host {
        let _ = std::fs::remove_dir_all(&h.dir);
    }
    let total = cases.len();
    if o.json {
        println!("{{\"summary\": {{\"total\": {total}, \"pass\": {pass}, \"fail\": {fail}, \"skip\": {skip}, \"snapshots\": {snap_diff}}}}}");
    } else {
        let skips = if skip > 0 { format!(", {skip} skipped") } else { String::new() };
        let snaps = if snap_diff > 0 { format!("; {} out of date", crate::many(snap_diff, "snapshot")) } else { String::new() };
        println!("{}: {pass} passed, {fail} failed{skips}{snaps}", crate::many(total, "test"));
    }
    if skip > 0 {
        eprintln!("{} did not run, so this does not count as passed", crate::many(skip, "test"));
    }
    if fail > 0 || skip > 0 || snap_diff > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// 测试宿主和编译好的镜像。
struct Host {
    xtest: PathBuf,
    dir: PathBuf,
    /// 编译失败的单元：名字和原因。
    failed: Vec<(String, String)>,
}

impl Host {
    /// 找到 `xtest`（和 `x` 放在同一个目录），把各单元编译成镜像放进临时目录；有工具的线，
    /// 工具说明照 `x build` 的样子放在镜像旁边（入口检查要用，agent.md 第 1 节）。
    fn new(p: &x_sema::Program, l: &x_lower::Lowered) -> Result<Host, String> {
        let name = format!("xtest{}", std::env::consts::EXE_SUFFIX);
        let xtest = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(&name))).filter(|p| p.is_file());
        let Some(xtest) = xtest else {
            return Err(format!("cannot find the test host {name} (it should be in the same directory as x, testing.md section 8)"));
        };
        let dir = std::env::temp_dir().join(format!("x-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: cannot create the directory: {e}", display(&dir)))?;
        let mut failed = Vec::new();
        let described = x_lower::tools::describe_tested(p);
        for u in l.units.iter().filter(|u| !u.library) {
            let path = dir.join(format!("{}.xs", u.name));
            let doc = crate::tool_doc(u, &described);
            if let Err(e) = x_codegen::build_with_tools(u, &path, doc.as_deref().map(str::as_bytes)) {
                failed.push((u.name.clone(), format!("{e:#}")));
                continue;
            }
            if let Some(doc) = doc {
                let tp = dir.join(format!("{}.tools.json", u.name));
                std::fs::write(&tp, doc).map_err(|e| format!("{}: cannot write: {e}", display(&tp)))?;
            }
        }
        Ok(Host { xtest, dir, failed })
    }

    /// 运行一个测试。通过时再查做过的 `act`：撤销以后回到原样；写了 `commutes` 的，换一种次序撤销结果也一样（testing.md 5.1）。
    fn check(&self, c: &Case, timeout: u64, acts: &Acts) -> Outcome {
        let (out, report) = self.run(c, timeout, false);
        let (Outcome::Pass, Some(report)) = (&out, report) else { return out };
        let failed = |reason: &str, message: String| Outcome::Fail(Failure { reason: reason.into(), message: Some(message), ..Failure::default() });
        if let Some(why) = not_undone(acts, &report) {
            return failed("undo", why);
        }
        if report.get("swap") != Some(&Json::Bool(true)) {
            return out;
        }
        match self.run(c, timeout, true) {
            (Outcome::Pass, Some(other)) => order_matters(acts, &report, &other).map_or(out, |why| failed("commutes", why)),
            // 先做的先撤以后，测试自己都通不过了。超时、宿主出错照原样报。
            (Outcome::Fail(f), _) if !matches!(f.reason.as_str(), "timeout" | "host") => {
                let why = f.message.as_deref().map(|m| format!(": {m}")).unwrap_or_default();
                failed("commutes", format!("when the first act is undone first, this test no longer passes: {}{why}", reason_text(&f.reason)))
            }
            (other, _) => other,
        }
    }

    /// 启动一次测试宿主。返回结果，和它最后一行的 JSON。`first`：撤销时先做的先撤（xir.md 14.5）。
    fn run(&self, c: &Case, timeout: u64, first: bool) -> (Outcome, Option<Json>) {
        // 测试单元或它要织入的线编译失败：跳过（代码生成还不支持）。
        let needs = std::iter::once(c.unit.name.as_str()).chain(c.unit.targets.iter().map(|t| t.strand.as_str()));
        for n in needs {
            if let Some((_, e)) = self.failed.iter().find(|(u, _)| u == n) {
                return (Outcome::Skip(format!("{n} failed to compile: {e}")), None);
            }
        }
        let image = self.dir.join(format!("{}.xs", c.unit.name));
        let child = Command::new(&self.xtest)
            .arg(&image)
            .arg("--images")
            .arg(&self.dir)
            .arg("--test")
            .arg(c.index.to_string())
            .args(if first { &["--undo", "first"][..] } else { &[] })
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(ch) => ch,
            Err(e) => return (Outcome::Skip(format!("cannot start the test host: {e}")), None),
        };
        let mut so = child.stdout.take();
        let mut se = child.stderr.take();
        let out_t = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(o) = so.as_mut() {
                let _ = o.read_to_string(&mut s);
            }
            s
        });
        let err_t = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(o) = se.as_mut() {
                let _ = o.read_to_string(&mut s);
            }
            s
        });
        let deadline = Instant::now() + Duration::from_secs(timeout);
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(_) => break None,
            }
        };
        let stdout = out_t.join().unwrap_or_default();
        let stderr = err_t.join().unwrap_or_default();
        let Some(status) = status else {
            return (Outcome::Fail(Failure { reason: "timeout".into(), message: Some(format!("took more than {timeout} seconds")), ..Failure::default() }), None);
        };
        let last = stdout.lines().rev().find(|l| !l.trim().is_empty()).and_then(json::parse);
        match (status.code(), last) {
            (Some(0 | 1), Some(j)) => (outcome(&j), Some(j)),
            (code, _) => {
                let code = code.map_or_else(|| "ended by a signal".to_string(), |c| format!("exit code {c}"));
                let tail: Vec<&str> = stderr.lines().rev().take(5).collect::<Vec<_>>().into_iter().rev().collect();
                let tail = if tail.is_empty() { String::new() } else { format!(": {}", tail.join(" / ")) };
                (Outcome::Fail(Failure { reason: "host".into(), message: Some(format!("the test host failed ({code}){tail}")), ..Failure::default() }), None)
            }
        }
    }
}

/// 测试宿主最后一行的 JSON → 结果。
fn outcome(j: &Json) -> Outcome {
    match j.get("status").and_then(Json::str) {
        Some("pass") => Outcome::Pass,
        Some("fail") => {
            let reason = j.get("reason").and_then(Json::str).unwrap_or("fail").to_string();
            let expect = j.get("expect").and_then(Json::u64).map(|id| (id, j.get("values").map(|v| v.arr().to_vec()).unwrap_or_default()));
            let message = j.get("message").and_then(Json::str).map(str::to_string);
            let logs = j.get("logs").map(|v| v.arr().iter().filter_map(|x| x.str().map(str::to_string)).take(MAX_LOGS).collect()).unwrap_or_default();
            Outcome::Fail(Failure { reason, message, expect, logs })
        }
        _ => Outcome::Fail(Failure { reason: "host".into(), message: Some(format!("the output of the test host is wrong: {}", j.dump())), ..Failure::default() }),
    }
}

/// `"文件:行:列"` → 文件、行、列（文件名里可以有 `:`，例如盘符）。
fn split_at(at: &str) -> (String, u32, u32) {
    let mut it = at.rsplitn(3, ':');
    let col = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let line = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let file = it.next().unwrap_or(at).to_string();
    (file, line, col)
}

fn platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "macos",
        o => o,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        a => a,
    };
    format!("{os}-{arch}")
}

/// 失败原因的说明（testing.md 6.2）。
fn reason_text(r: &str) -> &str {
    match r {
        "expect" => "expect is false",
        "tool" => "a tool call failed",
        "weave" => "weaving failed",
        "fail" => "the test failed",
        "offline" => "it touched the real world",
        "leak" => "something was left behind",
        "timeout" => "timeout",
        "undo" => "after undoing an act the state is not what it was before",
        "commutes" => "an act has commutes, but undoing in another order gives another result",
        "host" => "the test host failed",
        r => r,
    }
}

fn report(c: &Case, out: &Outcome, as_json: bool) {
    let rerun = format!("x test {} -k \"{}\"", c.file, c.desc.replace('\\', "\\\\").replace('"', "\\\""));
    // `expect` 失败：源码、位置和各个值（从测试单元的头部补上）。
    let shown = match out {
        Outcome::Fail(Failure { expect: Some((id, vals)), .. }) => c.unit.expects.iter().find(|e| e.id == *id).map(|e| {
            let (_, line, col) = split_at(&e.at);
            let vs: Vec<(String, Json)> = e.shows.iter().zip(vals).map(|(s, v)| (s.source.clone(), v.clone())).collect();
            (e, line, col, vs)
        }),
        _ => None,
    };
    // 哪里不对，一行一条：给人看的输出、`--json` 的 `text` 都是它。
    let why = |f: &Failure| -> Vec<String> {
        let mut out = Vec::new();
        match &shown {
            Some((e, _, _, vs)) => {
                out.push(format!("expect {}  ({})", e.source, e.at));
                out.extend(vs.iter().map(|(src, v)| format!("  {src} = {}", v.dump())));
            }
            None => {
                let m = f.message.as_deref().map(|m| format!(": {m}")).unwrap_or_default();
                out.push(format!("{}{m}", reason_text(&f.reason)));
            }
        }
        out.extend(f.logs.iter().map(|l| format!("log: {l}")));
        out
    };
    if as_json {
        let head = format!("\"test\": {}, \"file\": {}, \"line\": {}", esc(&c.desc), esc(&c.file), c.line);
        match out {
            Outcome::Pass => println!("{{{head}, \"status\": \"pass\"}}"),
            Outcome::Skip(m) => println!("{{{head}, \"status\": \"skip\", \"message\": {}, \"text\": {}}}", esc(m), esc(&format!("not run: {m}"))),
            Outcome::Fail(f) => {
                let mut s = format!("{{{head}, \"status\": \"fail\", \"reason\": {}", esc(&f.reason));
                if let Some((e, line, col, vs)) = &shown {
                    let vals: Vec<String> = vs.iter().map(|(src, v)| format!("{{\"source\": {}, \"value\": {}}}", esc(src), v.dump())).collect();
                    s += &format!(", \"expect\": {{\"line\": {line}, \"col\": {col}, \"source\": {}, \"values\": [{}]}}", esc(&e.source), vals.join(", "));
                }
                if let Some(m) = &f.message {
                    s += &format!(", \"message\": {}", esc(m));
                }
                s += &format!(", \"text\": {}", esc(&why(f).join("\n")));
                let logs: Vec<String> = f.logs.iter().map(|l| esc(l)).collect();
                s += &format!(", \"logs\": [{}], \"rerun\": {}, \"platform\": {}}}", logs.join(", "), esc(&rerun), esc(&platform()));
                println!("{s}");
            }
        }
        return;
    }
    match out {
        Outcome::Pass => println!("PASS {}:{} {}", c.file, c.line, c.desc),
        Outcome::Skip(m) => println!("SKIP {}:{} {} ({m})", c.file, c.line, c.desc),
        Outcome::Fail(f) => {
            println!("FAIL {}:{} {}", c.file, c.line, c.desc);
            for l in why(f) {
                println!("  {l}");
            }
            println!("  run again: {rerun}");
        }
    }
}

/// 相对当前目录的路径，用于显示和重跑的命令。
fn rel(p: &Path) -> PathBuf {
    std::env::current_dir().ok().and_then(|cwd| p.strip_prefix(&cwd).ok().map(Path::to_path_buf)).unwrap_or_else(|| p.to_path_buf())
}

/// 按行比较，只列出不同的行：`- 旧`、`+ 新`（最长公共子序列）。
fn diff(old: &str, new: &str) -> Vec<String> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let (n, m) = (a.len(), b.len());
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            i += 1;
            j += 1;
        } else if i < n && (j == m || lcs[i + 1][j] >= lcs[i][j + 1]) {
            out.push(format!("- {}", a[i].trim()));
            i += 1;
        } else {
            out.push(format!("+ {}", b[j].trim()));
            j += 1;
        }
    }
    out
}

/// JSON 字符串。
pub(crate) fn esc(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_lists_changed_lines() {
        let d = diff("a\nb\nc\n", "a\nB\nc\nd\n");
        assert_eq!(d, vec!["- b", "+ B", "+ d"]);
    }

    #[test]
    fn host_lines() {
        assert_eq!(split_at("E:/a/b_test.x:22:5"), ("E:/a/b_test.x".to_string(), 22, 5));
        assert!(matches!(outcome(&json::parse(r#"{"status": "pass"}"#).unwrap()), Outcome::Pass));
        let Outcome::Fail(f) = outcome(&json::parse(r#"{"status": "fail", "reason": "expect", "expect": 2, "values": [99], "logs": ["a"]}"#).unwrap()) else {
            panic!("应当失败")
        };
        assert_eq!((f.reason.as_str(), f.expect.map(|(i, v)| (i, v.len())), f.logs.len()), ("expect", Some((2, 1)), 1));
        let Outcome::Fail(f) = outcome(&json::parse(r#"{"ok": 1}"#).unwrap()) else { panic!("应当失败") };
        assert_eq!(f.reason, "host");
    }

    #[test]
    fn esc_quotes_and_controls() {
        assert_eq!(esc("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
    }
}
