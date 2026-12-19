//! X 语言命令行工具 `x`。
//!
//! ```text
//! x check <文件或目录>... [--json]   检查源码（语法与名字解析），报告诊断；有错误时退出码为 1
//! x parse <文件>                     打印语法树
//! x cases <文件或目录>...            运行用例（格式见 tests/README.md）
//! x xir <文件或目录>... [--json]     读入并校验 XIR 文本（spec/xir.md）；有错误时退出码为 1
//! x xir --print <文件>               校验 XIR 文本，再按规范的格式打印出来
//! x lower <文件或目录>... [--out 目录] 把源码降级成 XIR（spec/xir.md）；不写 --out 时打印出来
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod cases;

const USAGE: &str = "用法：
  x check <文件或目录>... [--json]   检查源码，报告诊断；有错误时退出码为 1
  x parse <文件>                     打印语法树
  x cases <文件或目录>...            运行用例（格式见 tests/README.md）
  x xir <文件或目录>... [--json]     读入并校验 XIR 文本（spec/xir.md）；有错误时退出码为 1
  x xir --print <文件>               校验 XIR 文本，再按规范的格式打印出来
  x lower <文件或目录>... [--out 目录] 把源码降级成 XIR；不写 --out 时打印出来";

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
        "lower" => lower(&args[1..]),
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

/// `x lower`：先做完整的检查，没有错误才降级。每个单元写成 `目录/单元名.xir`，或者依次打印出来。
fn lower(args: &[String]) -> ExitCode {
    let mut paths: Vec<&str> = Vec::new();
    let mut out: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--out" {
            match args.get(i + 1) {
                Some(d) => out = Some(d),
                None => {
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                }
            }
            i += 2;
            continue;
        }
        if args[i].starts_with("--") {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
        paths.push(&args[i]);
        i += 1;
    }
    if paths.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let p = match x_sema::load_program(&paths) {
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
    for fd in &p.report.diags {
        errors += 1;
        println!("{}", fd.diag.render(&fd.file));
    }
    if errors > 0 {
        eprintln!("检查发现 {errors} 个错误，没有降级");
        return ExitCode::from(1);
    }
    let l = x_lower::lower(&p);
    for (f, d) in &l.diags {
        errors += 1;
        println!("{}", d.render(&p.world.files[*f].disp));
    }
    for (u, ds) in &l.invalid {
        for d in ds {
            errors += 1;
            println!("{}", d.render(&format!("<降级生成的 {u}>")));
        }
    }
    match out {
        Some(dir) => {
            if let Err(e) = std::fs::create_dir_all(dir) {
                eprintln!("{dir}: 无法创建目录：{e}");
                return ExitCode::from(2);
            }
            for u in &l.units {
                let path = Path::new(dir).join(format!("{}.xir", u.name));
                if let Err(e) = std::fs::write(&path, x_xir::print(u)) {
                    eprintln!("{}: 无法写入：{e}", display(&path));
                    return ExitCode::from(2);
                }
            }
        }
        None => {
            for (k, u) in l.units.iter().enumerate() {
                if k > 0 {
                    println!();
                }
                print!("{}", x_xir::print(u));
            }
        }
    }
    if errors == 0 {
        eprintln!("降级成 {} 个 XIR 单元，没有错误", l.units.len());
        ExitCode::SUCCESS
    } else {
        eprintln!("降级成 {} 个 XIR 单元，共 {errors} 个错误", l.units.len());
        ExitCode::from(1)
    }
}
