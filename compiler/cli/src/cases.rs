//! 用例运行器：`x cases`。用例格式见 tests/README.md。
//!
//! 用例文件开头的注释行写明期望：
//!
//! ```text
//! // case: 一句话说明
//! // stage: syntax
//! // expect: ok
//! // expect: error X0012 @ 5
//! ```

use std::path::Path;
use std::process::ExitCode;

use crate::{collect, display, read};

/// 目前已实现的阶段。其他阶段的用例会被跳过，等实现后自动生效。
const STAGES: &[&str] = &["syntax"];

#[derive(Debug, PartialEq)]
struct Expected {
    code: String,
    line: Option<u32>,
}

struct Case {
    stage: String,
    ok: bool,
    errors: Vec<Expected>,
}

fn parse_header(src: &str) -> Result<Case, String> {
    let mut case = Case { stage: "syntax".into(), ok: false, errors: Vec::new() };
    let mut has_case = false;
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
            "case" => has_case = true,
            "stage" => case.stage = value.to_string(),
            "expect" => {
                if value == "ok" {
                    case.ok = true;
                } else if let Some(rest) = value.strip_prefix("error") {
                    let rest = rest.trim();
                    let (code, line) = match rest.split_once('@') {
                        Some((c, l)) => {
                            let l = l.trim().parse::<u32>().map_err(|_| format!("`expect: {value}` 里的行号不是整数"))?;
                            (c.trim(), Some(l))
                        }
                        None => (rest, None),
                    };
                    let valid = code.len() == 5 && code.starts_with('X') && code[1..].chars().all(|c| c.is_ascii_digit());
                    if !valid {
                        return Err(format!("`expect: {value}` 里的错误码格式不对，应为 X 加 4 位数字"));
                    }
                    case.errors.push(Expected { code: code.to_string(), line });
                } else {
                    return Err(format!("看不懂 `expect: {value}`；应为 `ok` 或 `error XNNNN [@ 行号]`"));
                }
            }
            _ => {}
        }
    }
    if !has_case {
        return Err("缺少 `// case: 说明`".into());
    }
    if case.ok == !case.errors.is_empty() {
        return Err(if case.ok {
            "`expect: ok` 不能和 `expect: error` 同时出现".into()
        } else {
            "缺少 `// expect: ...`".into()
        });
    }
    Ok(case)
}

enum Outcome {
    Pass,
    Skip(String),
    Fail(Vec<String>),
}

fn run_case(path: &Path) -> Outcome {
    let src = match read(path) {
        Ok(s) => s,
        Err(e) => return Outcome::Fail(vec![e]),
    };
    let case = match parse_header(&src) {
        Ok(c) => c,
        Err(e) => return Outcome::Fail(vec![format!("用例头格式错误：{e}")]),
    };
    if !STAGES.contains(&case.stage.as_str()) {
        return Outcome::Skip(format!("阶段 `{}` 尚未实现", case.stage));
    }
    let diags = x_syntax::parse_source(&src).diags;
    let mut problems = Vec::new();
    for e in &case.errors {
        let found = diags.iter().any(|d| d.code == e.code && e.line.map_or(true, |l| d.line == l));
        if !found {
            match e.line {
                Some(l) => problems.push(format!("期望第 {l} 行报 {}，但没有报", e.code)),
                None => problems.push(format!("期望报 {}，但没有报", e.code)),
            }
        }
    }
    for d in &diags {
        if !case.errors.iter().any(|e| e.code == d.code) {
            problems.push(format!("意外的诊断 {}:{}: {} {}", d.line, d.col, d.code, d.message));
        }
    }
    if problems.is_empty() {
        Outcome::Pass
    } else {
        if !diags.is_empty() {
            problems.push("实际诊断：".into());
            for d in &diags {
                problems.push(format!("  {}:{}: {} {}", d.line, d.col, d.code, d.message));
            }
        }
        Outcome::Fail(problems)
    }
}

pub fn run(paths: &[&str]) -> ExitCode {
    let files = match collect(paths) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let (mut pass, mut fail, mut skip) = (0, 0, 0);
    for f in &files {
        let name = display(f);
        match run_case(f) {
            Outcome::Pass => {
                pass += 1;
                println!("PASS {name}");
            }
            Outcome::Skip(why) => {
                skip += 1;
                println!("SKIP {name}（{why}）");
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
    println!("\n共 {} 个用例：通过 {pass}，失败 {fail}，跳过 {skip}", files.len());
    if fail == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
