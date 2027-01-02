//! 判定：一段代码走完检查、排版、降级、代码生成，看有没有出错。只编译，不运行。

use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use x_syntax::Diag;

/// 一处问题。`kind` 相同的算同一个问题，只留一个例子。
pub struct Bad {
    pub kind: String,
    pub detail: String,
}

/// 走到了哪一步，用来看这些例子有没有用。
#[derive(Default, Clone, Copy)]
pub struct Reach {
    pub checked: bool,
    pub lowered: bool,
    pub images: u32,
}

thread_local! {
    static PANIC: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

/// 崩溃时记下在哪一行、说了什么，不打印。
pub fn quiet_panics() {
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map_or("?".into(), |l| format!("{}:{}", l.file().replace('\\', "/"), l.line()));
        let at = at.rsplit_once("compiler/").map_or(at.clone(), |(_, s)| s.to_string());
        let text = info.payload().downcast_ref::<String>().cloned().or_else(|| info.payload().downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        PANIC.with(|p| *p.borrow_mut() = Some((at, text)));
    }));
}

/// 运行一步。崩溃时记下来，返回 `None`。
fn step<T>(name: &str, bad: &mut Vec<Bad>, f: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => Some(v),
        Err(_) => {
            let (at, text) = PANIC.with(|p| p.borrow_mut().take()).unwrap_or_default();
            // `fs.read` 是名字解析里为旧用例留的例外（compiler/sema/src/resolve.rs 的 foreign_def），去掉以后删掉这一句。
            if text.contains("kind: Name(\"fs\")") {
                return None;
            }
            bad.push(Bad { kind: format!("crash {at}"), detail: format!("{name}: {text}") });
            None
        }
    }
}

fn load(path: &Path, text: &str) -> Result<x_sema::Program, String> {
    let abs = x_sema::abs_path(path);
    let overlay = HashMap::from([(abs.clone(), text.to_string())]);
    x_sema::load_program_overlay(&[&abs.to_string_lossy()], overlay)
}

fn codes(p: &x_sema::Program) -> Vec<&'static str> {
    let mut all: Vec<_> = p.report.diags.iter().map(|d| d.diag.code).collect();
    all.sort_unstable();
    all
}

/// 诊断的位置和改法都要落在文件里面。行列从 1 数，列按字符数；可以指向末尾之后的一格。
fn outside(d: &Diag, lines: &[usize]) -> Option<String> {
    let room = |line: u32| lines.get((line as usize).wrapping_sub(1)).copied();
    match room(d.line) {
        None => return Some(format!("{} is on line {}, but the file has only {} lines", d.code, d.line, lines.len())),
        Some(n) if d.col == 0 || d.col as usize > n + 1 => return Some(format!("{} is on line {} column {}, but the line has only {n} characters", d.code, d.line, d.col)),
        _ => {}
    }
    let f = d.fix.as_ref()?;
    match room(f.line) {
        Some(n) if f.col > 0 && (f.col - 1 + f.len) as usize <= n => None,
        _ => Some(format!("the fix for {} starts on line {} column {} and covers {} characters, past the end of the line", d.code, f.line, f.col, f.len)),
    }
}

/// 和诊断里的行号对得上的分行：换行是 `\n`，行尾的 `\r` 占一列。
fn lines(text: &str) -> Vec<usize> {
    text.strip_prefix('\u{feff}').unwrap_or(text).split('\n').map(|l| l.chars().count()).collect()
}

/// `dir`：放镜像的临时目录。
pub fn judge(path: &Path, text: &str, dir: &Path) -> (Vec<Bad>, Reach) {
    let mut bad = vec![];
    let mut reach = Reach::default();
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some(loaded) = step("check", &mut bad, || load(path, text)) else { return (bad, reach) };
    // 读不了的包之类，说清楚就行。
    let Ok(program) = loaded else { return (bad, reach) };

    let size = lines(text);
    let here = x_sema::abs_path(path);
    for d in &program.report.diags {
        if d.path == here {
            if let Some(why) = outside(&d.diag, &size) {
                bad.push(Bad { kind: format!("position {}", d.diag.code), detail: why });
            }
        }
        let _ = d.diag.render_json(&d.file);
    }

    format(path, text, &program, &mut bad);

    let errors = program.report.diags.iter().any(|d| !d.diag.is_warning()) || !program.report.io_errors.is_empty() || !program.hidden_errors().is_empty();
    if errors {
        return (bad, reach);
    }
    reach.checked = true;
    for (version, tests) in [(x_xir::Version::V0_2, false), (x_xir::Version::V0_2, true), (x_xir::Version::V0_1, false)] {
        if tests && !x_syntax::is_test_file(&name) {
            continue;
        }
        let what = if version == x_xir::Version::V0_1 { "lowering (0.1)" } else { "lowering" };
        let options = x_lower::Options { xir: version, tests };
        let Some(low) = step(what, &mut bad, || x_lower::lower_with(&program, options)) else { continue };
        for (unit, ds) in &low.invalid {
            let Some(d) = ds.first() else { continue };
            bad.push(Bad { kind: format!("invalid XIR {}", d.code), detail: format!("{what}, {unit}: {}", d.message) });
        }
        for (f, d) in &low.diags {
            if !d.code.starts_with("X11") {
                bad.push(Bad { kind: format!("lowering diagnostic {}", d.code), detail: d.message.clone() });
            }
            if program.world.files[*f].path == here {
                if let Some(why) = outside(d, &size) {
                    bad.push(Bad { kind: format!("position {}", d.code), detail: why });
                }
            }
        }
        if !low.invalid.is_empty() || !low.diags.is_empty() {
            continue;
        }
        reach.lowered = true;
        step("tool descriptions", &mut bad, || {
            x_lower::tools::document(&x_lower::tools::describe(&program));
            x_lower::tools::describe_built(&program);
        });
        // 一个测试也没有的测试单元，`x test` 不编译它。
        for unit in low.units.iter().filter(|u| !u.library && !(u.test && u.tests.is_empty())) {
            let out = dir.join("a.xs");
            match step("code generation", &mut bad, || x_codegen::build(unit, &out)) {
                Some(Ok(())) => reach.images += 1,
                Some(Err(e)) => {
                    let text = format!("{e:#}");
                    // 用了 0.2 才有的写法，按 0.1 编译就该这样说。类型套了 64 层以上，说得也清楚。
                    if (version == x_xir::Version::V0_1 && text.contains("needs XIR 0.2")) || text.contains("nested too deeply, at most 64 levels are allowed") {
                        continue;
                    }
                    // 名字每个例子都不同，去掉以后才能归类。
                    let kind: String = text.split('`').step_by(2).collect::<String>().chars().filter(|c| !c.is_ascii_digit()).take(60).collect();
                    bad.push(Bad { kind: format!("build failed {kind}"), detail: format!("{what}, {}: {text}", unit.name) });
                }
                None => {}
            }
        }
    }
    (bad, reach)
}

/// 排版以后诊断不变，再排一次内容不变。
fn format(path: &Path, text: &str, program: &x_sema::Program, bad: &mut Vec<Bad>) {
    let once = match step("format", bad, || x_fmt::format(text)) {
        Some(Ok(s)) => s,
        Some(Err(x_fmt::Error::Internal(why))) => {
            let kind: String = why.chars().filter(|c| !c.is_ascii_digit()).take(40).collect();
            return bad.push(Bad { kind: format!("format failed {kind}"), detail: why });
        }
        _ => return,
    };
    match step("format again", bad, || x_fmt::format(&once)) {
        Some(Ok(twice)) if twice == once => {}
        Some(Ok(twice)) => {
            let line = once.lines().zip(twice.lines()).find(|(a, b)| a != b).map_or(String::new(), |(a, b)| format!("{a:?} became {b:?}"));
            bad.push(Bad { kind: "formatting twice gives different text".into(), detail: line });
        }
        Some(Err(e)) => bad.push(Bad { kind: "formatted text cannot be formatted again".into(), detail: format!("{e:?}") }),
        None => {}
    }
    // 制表符、缩进和大括号对不上：排版会改掉它们，后面的检查也就不一样了。
    if once == text || codes(program).iter().any(|c| matches!(*c, "X0010" | "X0012")) {
        return;
    }
    if let Some(Ok(after)) = step("check after format", bad, || load(path, &once)) {
        let (a, b) = (codes(program), codes(&after));
        if a != b {
            let first = a.iter().find(|c| a.iter().filter(|x| x == c).count() != b.iter().filter(|x| x == c).count()).or(b.first()).copied().unwrap_or_default();
            bad.push(Bad { kind: format!("diagnostics changed after format {first}"), detail: format!("{a:?} became {b:?}") });
        }
    }
}

/// 磁盘上的文件不是 UTF-8 时，要说读不了，不能崩溃。
pub fn raw(file: &PathBuf, content: &[u8]) -> Vec<Bad> {
    let mut bad = vec![];
    if std::fs::write(file, content).is_ok() {
        step("read file", &mut bad, || x_sema::load_program(&[&file.to_string_lossy()]).map(|p| p.report.io_errors.len()));
    }
    bad
}
