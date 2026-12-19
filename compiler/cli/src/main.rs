//! X 语言命令行工具 `x`。
//!
//! ```text
//! x check <文件或目录>... [--json]   检查源码（语法与名字解析），报告诊断；有错误时退出码为 1
//! x parse <文件>                     打印语法树
//! x cases <文件或目录>...            运行用例（格式见 tests/README.md）
//! x xir <文件或目录>... [--json]     读入并校验 XIR 文本（spec/xir.md）；有错误时退出码为 1
//! x xir --print <文件>               校验 XIR 文本，再按规范的格式打印出来
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod cases;

const USAGE: &str = "用法：
  x check <文件或目录>... [--json]   检查源码，报告诊断；有错误时退出码为 1
  x parse <文件>                     打印语法树
  x cases <文件或目录>...            运行用例（格式见 tests/README.md）
  x xir <文件或目录>... [--json]     读入并校验 XIR 文本（spec/xir.md）；有错误时退出码为 1
  x xir --print <文件>               校验 XIR 文本，再按规范的格式打印出来";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let json = args.iter().any(|a| a == "--json");
    let paths: Vec<&str> = args[1..].iter().filter(|a| !a.starts_with("--")).map(|s| s.as_str()).collect();
    match cmd.as_str() {
        "check" if !paths.is_empty() => check(&paths, json),
        "parse" if paths.len() == 1 => parse(paths[0]),
        "cases" if !paths.is_empty() => cases::run(&paths),
        "xir" if args.iter().any(|a| a == "--print") && paths.len() == 1 => xir_print(paths[0]),
        "xir" if !paths.is_empty() && !args.iter().any(|a| a == "--print") => xir(&paths, json),
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// 把参数里的文件和目录展开成扩展名为 `ext` 的文件列表（目录递归查找，结果排序）。
pub fn collect(paths: &[&str], ext: &str) -> Result<Vec<PathBuf>, String> {
    fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) -> Result<(), String> {
        let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: 无法读取目录：{e}", dir.display()))?;
        for entry in rd {
            let p = entry.map_err(|e| e.to_string())?.path();
            if p.is_dir() {
                walk(&p, ext, out)?;
            } else if p.extension().is_some_and(|e| e == ext) {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    for p in paths {
        let path = Path::new(p);
        if path.is_dir() {
            walk(path, ext, &mut out)?;
        } else if path.is_file() {
            out.push(path.to_path_buf());
        } else {
            return Err(format!("{p}: 文件或目录不存在"));
        }
    }
    out.sort();
    Ok(out)
}

pub fn read(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: 无法读取：{e}", path.display()))?;
    String::from_utf8(bytes).map_err(|_| format!("{}: 不是有效的 UTF-8 文本", path.display()))
}

pub fn display(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn check(paths: &[&str], json: bool) -> ExitCode {
    let report = match x_sema::check_paths(paths) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let mut errors = report.io_errors.len();
    for e in &report.io_errors {
        eprintln!("{e}");
    }
    for fd in &report.diags {
        errors += 1;
        if json {
            println!("{}", fd.diag.render_json(&fd.file));
        } else {
            println!("{}", fd.diag.render(&fd.file));
        }
    }
    if !json {
        if errors == 0 {
            eprintln!("检查了 {} 个文件，没有错误", report.files);
        } else {
            eprintln!("检查了 {} 个文件，共 {errors} 个错误", report.files);
        }
    }
    if errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn parse(path: &str) -> ExitCode {
    let src = match read(Path::new(path)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let parsed = x_syntax::parse_file(path, &src);
    for d in &parsed.diags {
        eprintln!("{}", d.render(path));
    }
    if let Some(file) = parsed.file {
        println!("{file:#?}");
    }
    if parsed.diags.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn xir(paths: &[&str], json: bool) -> ExitCode {
    let files = match collect(paths, "xir") {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let mut errors = 0;
    for f in &files {
        let name = display(f);
        let src = match read(f) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{e}");
                errors += 1;
                continue;
            }
        };
        for d in x_xir::check(&src).1 {
            errors += 1;
            if json {
                println!("{}", d.render_json(&name));
            } else {
                println!("{}", d.render(&name));
            }
        }
    }
    if !json {
        if errors == 0 {
            eprintln!("检查了 {} 个 XIR 文件，没有错误", files.len());
        } else {
            eprintln!("检查了 {} 个 XIR 文件，共 {errors} 个错误", files.len());
        }
    }
    if errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn xir_print(path: &str) -> ExitCode {
    let src = match read(Path::new(path)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let (unit, diags) = x_xir::check(&src);
    if !diags.is_empty() {
        for d in &diags {
            eprintln!("{}", d.render(path));
        }
        return ExitCode::from(1);
    }
    print!("{}", x_xir::print(&unit));
    ExitCode::SUCCESS
}
