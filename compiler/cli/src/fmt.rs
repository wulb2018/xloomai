//! `x fmt`：把源码排成规定的格式（spec/format.md）。

use std::io::{Read, Write};
use std::path::Path;
use std::process::ExitCode;

use crate::{collect, display, read};

/// `args`：`fmt` 之后的全部参数。
pub fn run(args: &[String]) -> Option<ExitCode> {
    let check = args.iter().any(|a| a == "--check");
    let paths: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--check").collect();
    if paths == ["-"] && !check {
        return Some(stdin());
    }
    if paths.is_empty() || paths.iter().any(|p| p.starts_with('-')) {
        return None;
    }
    Some(files(&paths, check))
}

fn stdin() -> ExitCode {
    let mut bytes = Vec::new();
    if let Err(e) = std::io::stdin().read_to_end(&mut bytes) {
        eprintln!("cannot read standard input: {e}");
        return ExitCode::from(1);
    }
    let Ok(src) = String::from_utf8(bytes) else {
        eprintln!("standard input is not valid UTF-8 text");
        return ExitCode::from(1);
    };
    match x_fmt::format(&src) {
        Ok(out) => match std::io::stdout().write_all(out.as_bytes()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::from(1),
        },
        Err(e) => {
            report("<stdin>", &e);
            ExitCode::from(1)
        }
    }
}

fn files(paths: &[&str], check: bool) -> ExitCode {
    let files = match collect(paths, "x") {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let (mut changed, mut failed) = (0, 0);
    for f in &files {
        match one(f, check) {
            Ok(false) => {}
            Ok(true) => {
                changed += 1;
                println!("{}", display(f));
            }
            Err(()) => failed += 1,
        }
    }
    let rest = if failed > 0 { format!(", {failed} could not be formatted") } else { String::new() };
    if check {
        eprintln!("checked {}, {changed} to format{rest}", crate::many(files.len(), "file"));
    } else {
        eprintln!("checked {}, formatted {changed}{rest}", crate::many(files.len(), "file"));
    }
    if failed > 0 || (check && changed > 0) {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// 处理一个文件，返回它是不是需要改动。出错时已经打印了原因。
fn one(path: &Path, check: bool) -> Result<bool, ()> {
    let src = read(path).map_err(|e| eprintln!("{e}"))?;
    let out = x_fmt::format(&src).map_err(|e| report(&display(path), &e))?;
    if out == src {
        return Ok(false);
    }
    if !check {
        std::fs::write(path, out).map_err(|e| eprintln!("{}: cannot write: {e}", display(path)))?;
    }
    Ok(true)
}

fn report(name: &str, e: &x_fmt::Error) {
    match e {
        x_fmt::Error::Source(diags) => {
            for d in diags {
                eprintln!("{}", d.render(name));
            }
        }
        x_fmt::Error::Internal(why) => {
            eprintln!("{name}: bug in the formatter, the file was not changed: {why}; please send this file to the developers of X");
        }
    }
}
