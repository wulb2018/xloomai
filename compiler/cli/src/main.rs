//! X 语言命令行工具 `x`。
//!
//! ```text
//! x doctor [--json]                 检查同目录运行和测试工具的目标头
//! x new <目录>                       建一个新项目（spec/run.md）
//! x abi <声明.json> --target <目标> [--emit json|x|c-check|c-header] 计算目标 C 布局并校验函数签名
//! x run <文件或目录> [工具 [名字=值]...]
//!                                    编译并运行（spec/run.md）
//! x run <目录> -- [参数]...           运行有 `start` 的命令行程序（spec/run.md 第 3 节）
//! x check <文件或目录>... [--json]   检查源码（语法与名字解析），报告诊断；有错误时退出码为 1
//! x parse <文件>                     打印语法树
//! x fmt [--check] <文件或目录>...    把源码排成规定的格式（spec/format.md）
//! x cases <文件或目录>...            运行用例（格式见 tests/README.md）
//! x xir <文件或目录>... [--json]     读入并校验 XIR 文本（spec/xir.md）；有错误时退出码为 1
//! x xir --print <文件>               校验 XIR 文本，再按规范的格式打印出来
//! x lower <文件或目录>... [--out 目录] 把源码降级成 XIR（spec/xir.md）；不写 --out 时打印出来
//! x build <文件或目录>... [--out 目录] [--locked] [--offline] [--update] [--json]
//!                                    解析依赖，检查、降级，再把每根线编译成镜像 `目录/线的全名.xs`（默认目录 build）
//! x lsp                              语言服务器，编辑器启动它（spec/lsp.md）
//! x --version                        版本号
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod abi;
mod cases;
mod doctor;
mod fix;
mod fmt;
mod json;
mod native;
mod new;
mod run;
mod test;
mod undone;

/// 构建清单和运行提示共用同一份依赖到放行种类的对应关系。
fn local_grant(target: &str) -> Option<&'static str> {
    match target {
        "std.fs.Folder" | "std.system.Folder" | "std.system.Readers" => Some("folder"),
        "std.process.Program" | "std.system.Program" => Some("program"),
        _ => None,
    }
}

const USAGE: &str = "用法：
  x doctor [--json]                 检查同目录 xhost 和 xtest 的目标头（spec/support.md）
  x new <目录>                       建一个新项目，里面是一根能运行的线和它的测试
  x native <文件.x> --target <目标> [--allocator caller]
                                     检查受信目标并输出原生操作序列（spec/native.md）
  x abi <声明.json> --target <目标> [--emit json|x|c-check|c-header]
                                     输出 C 布局与函数签名、X 声明、C11 校验代码或独立头文件（spec/c-abi.md）
  x abi <声明.json> --target <目标> --bind <请求.json> <库.json>
                                     离线核对系统包与原生库，不装载或放行
  x run <文件或目录> [工具 [名字=值]...] [--yes] [--json] [宿主的选项]
                                     编译并运行（spec/run.md）。写了工具就调用一次，打印结果；不写就一直运行，
                                     一行一个命令。--yes 直接同意要人点头的事；
                                     --keep-tool \"工具 名字=值\" 让一个工具一直运行；
                                     --allow-net、--allow-read、--state 等选项交给宿主
  x run <目录> [宿主的选项] -- [参数]...
                                     运行 x.pack 里有 start 的命令行程序，-- 后面的都交给它
  x check <文件或目录>... [--fix] [--json]
                                     检查源码，报告诊断；有错误时退出码为 1。
                                     --fix 先把能机械改的直接改进文件，再报告剩下的
  x parse <文件>                     打印语法树
  x fmt [--check] <文件或目录>...    把源码排成规定的格式（spec/format.md），直接改写文件；
                                     --check 只列出需要整理的文件，有的话退出码为 1；x fmt - 从标准输入读
  x cases <文件或目录>...            运行用例（格式见 tests/README.md）
  x xir <文件或目录>... [--json]     读入并校验 XIR 文本（spec/xir.md）；有错误时退出码为 1
  x xir --print <文件>               校验 XIR 文本，再按规范的格式打印出来
  x lower <文件或目录>... [--out 目录] [--xir 0.1] [--tests]
                                     把源码降级成 XIR；不写 --out 时打印出来。默认产出 xir 0.2：
                                     会等待的代码编译成可以停下的状态机；--xir 0.1 产出旧版（等待都阻塞）。
                                     --tests 再降级测试文件里的线和每个模块的测试单元（xir.md 第 14 节）
  x build <文件或目录>... [--out 目录] [--locked] [--offline] [--update] [--json] [--xir 0.1]
                                     先解析包的依赖（下载 git 依赖、写 x.lock），再检查、降级，
                                     把每根线编译成可织入的镜像 .xs（默认放在 build 目录）
                                     --locked 不改 x.lock；--offline 不联网；--update 重新选 git 依赖的版本
                                     xir 0.2 生成 ABI v6 镜像，--xir 0.1 生成 ABI v5 镜像；
                                     有工具的线另写一份工具说明 单元名.tools.json（spec/agent.md）
  x tools <文件或目录>...            检查源码，把每根线的工具说明打印成 JSON（spec/agent.md 第 1 节）
  x test [路径...] [-k 文字] [--json] [--update] [--timeout 秒]
                                     运行 _test.x 里的测试，比较工具说明的快照（spec/testing.md）；
                                     -k 只运行说明里含这段文字的测试，--update 更新快照
  x lsp                              语言服务器，由编辑器启动（spec/lsp.md）
  x --version                        版本号";

/// 分析和降级按语法树递归，嵌套很深的源码需要比主线程默认（Windows 上 1 MB）更大的栈。只是预留地址，用到才占内存。
const STACK: usize = 256 << 20;

fn main() -> ExitCode {
    quit_when_unread();
    match std::thread::Builder::new().stack_size(STACK).spawn(command).map(|t| t.join()) {
        Ok(Ok(code)) => code,
        // 原因已经由 panic 自己写出来了。
        Ok(Err(_)) => ExitCode::from(101),
        Err(e) => {
            eprintln!("x 启动不了，可能是内存不够：{e}");
            ExitCode::from(101)
        }
    }
}

/// `x build … | head -1`：对方读够了就关掉管道。`println!` 这时会 panic，改成安静地退出；写不进去是别的原因
/// （例如磁盘满了）就说明原因。
fn quit_when_unread() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let text = info.payload().downcast_ref::<String>().map(String::as_str).unwrap_or_default();
        let Some(why) = text.strip_prefix("failed printing to ") else { return usual(info) };
        // Linux 是 32；Windows 是 232（管道正在关闭）或 109（管道已经结束）。
        let closed = ["(os error 32)", "(os error 232)", "(os error 109)"].iter().any(|e| why.contains(e));
        if !closed {
            let _ = std::io::Write::write_fmt(&mut std::io::stderr(), format_args!("写不出结果：{why}\n"));
        }
        std::process::exit(1);
    }));
}

fn command() -> ExitCode {
    // 先跳过程序自身的系统路径，避免启动目录中的非文本单元导致 args() 崩溃。
    // 其余参数进入文本命令协议，不能把有损转换后的名字交给文件操作。
    let mut args = Vec::new();
    for (index, arg) in std::env::args_os().skip(1).enumerate() {
        let Ok(text) = arg.into_string() else {
            eprintln!("x：第 {} 个参数无法无损转换为文本，请改用可表示的参数。", index + 1);
            return ExitCode::from(2);
        };
        args.push(text);
    }
    let Some(cmd) = args.first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let json = args.iter().any(|a| a == "--json");
    let paths: Vec<&str> = args[1..].iter().filter(|a| !a.starts_with("--")).map(|s| s.as_str()).collect();
    match cmd.as_str() {
        "doctor" => doctor::run(&args[1..]),
        "native" => native::run(&args[1..]),
        "abi" => abi::run(&args[1..]),
        "new" if args.len() == 2 && !args[1].starts_with('-') => new::run(&args[1]),
        "run" => run::run(&args[1..]).unwrap_or_else(|| {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }),
        "check" if !paths.is_empty() => check(&paths, json, args.iter().any(|a| a == "--fix")),
        "parse" if paths.len() == 1 => parse(paths[0]),
        "fmt" => fmt::run(&args[1..]).unwrap_or_else(|| {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }),
        "cases" if !paths.is_empty() => cases::run(&paths),
        "xir" if args.iter().any(|a| a == "--print") && paths.len() == 1 => xir_print(paths[0]),
        "xir" if !paths.is_empty() && !args.iter().any(|a| a == "--print") => xir(&paths, json),
        "lower" => lower(&args[1..]),
        "build" => build(&args[1..]),
        "tools" if !paths.is_empty() && args[1..].iter().all(|a| !a.starts_with("--")) => tools(&paths),
        "test" => test::run(&args[1..]),
        // 编辑器的客户端习惯加上 `--stdio`；只支持这一种通道。
        "lsp" if args[1..].iter().all(|a| a == "--stdio") => ExitCode::from(x_lsp::run()),
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        "--version" | "-V" if args.len() == 1 => {
            println!("x {}", env!("CARGO_PKG_VERSION"));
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

fn check(paths: &[&str], json: bool, fix: bool) -> ExitCode {
    if fix {
        match fix::apply(paths) {
            Ok(done) => {
                for f in &done {
                    if json {
                        let (file, text) = (x_syntax::diag::json_str(&f.file), x_syntax::diag::json_str(&f.text));
                        println!("{{\"file\":{file},\"line\":{},\"fixed\":\"{}\",\"text\":{text}}}", f.line, f.code);
                    } else {
                        println!("{}:{}: 已改 {}: {}", f.file, f.line, f.code, f.text);
                    }
                }
            }
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        }
    }
    let report = match x_sema::check_paths(paths) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let mut errors = report.io_errors.len();
    let mut warnings = 0;
    for e in &report.io_errors {
        eprintln!("{e}");
    }
    for fd in &report.diags {
        if fd.diag.is_warning() {
            warnings += 1;
        } else {
            errors += 1;
        }
        if json {
            println!("{}", fd.diag.render_json(&fd.file));
        } else {
            println!("{}", fd.diag.render(&fd.file));
        }
    }
    if !json {
        eprintln!("检查了 {} 个文件，{}", report.files, tally(errors, warnings));
    }
    if errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// "没有错误"、"共 2 个错误"、"没有错误，有 1 个警告"、"共 2 个错误、1 个警告"。
fn tally(errors: usize, warnings: usize) -> String {
    match (errors, warnings) {
        (0, 0) => "没有错误".to_string(),
        (0, w) => format!("没有错误，有 {w} 个警告"),
        (e, 0) => format!("共 {e} 个错误"),
        (e, w) => format!("共 {e} 个错误、{w} 个警告"),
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

/// `x lower`、`x build` 的参数：文件或目录，以及可选的 `--out 目录`。`flags` 是另外允许的开关，
/// 出现了的记在 `seen` 里。参数不对时返回 `None`。
/// `--xir 0.1` / `--xir 0.2`：降级产出的 XIR 版本（命令行默认 0.2，xir.md 12.6）。返回去掉它以后的参数；
/// 写错时返回 `None`。
fn xir_arg(args: &[String]) -> Option<(Vec<String>, x_lower::Options)> {
    let mut rest = Vec::new();
    let mut opts = x_lower::Options { xir: x_xir::Version::V0_2, ..Default::default() };
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--tests" {
            opts.tests = true;
            i += 1;
            continue;
        }
        if args[i] == "--xir" {
            opts.xir = match args.get(i + 1).map(String::as_str) {
                Some("0.1") => x_xir::Version::V0_1,
                Some("0.2") => x_xir::Version::V0_2,
                _ => return None,
            };
            i += 2;
            continue;
        }
        rest.push(args[i].clone());
        i += 1;
    }
    Some((rest, opts))
}

fn out_args<'a>(args: &'a [String], flags: &[&str], seen: &mut Vec<&'a str>) -> Option<(Vec<&'a str>, Option<&'a str>)> {
    let mut paths: Vec<&str> = Vec::new();
    let mut out: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--out" {
            out = Some(args.get(i + 1)?);
            i += 2;
            continue;
        }
        if flags.contains(&args[i].as_str()) {
            seen.push(&args[i]);
            i += 1;
            continue;
        }
        if args[i].starts_with("--") {
            return None;
        }
        paths.push(&args[i]);
        i += 1;
    }
    (!paths.is_empty()).then_some((paths, out))
}

/// 诊断写到哪里。
enum Show {
    /// 标准输出，给人看的一两行。
    Text,
    /// 标准输出，每条一行 JSON（diagnostics.md 第 1 节）。
    Json,
    /// 标准错误：标准输出留给程序的结果。
    Aside,
}

/// 先做完整的检查，没有错误才降级。打印检查和降级的诊断，返回降级结果和错误数；检查有错误时返回退出码。
/// `resolve`：读入之前先解析包的依赖（`x build`）。
fn check_and_lower(paths: &[&str], what: &str, resolve: Option<x_pack::Options>, opts: x_lower::Options, to: Show) -> Result<(x_sema::Program, x_lower::Lowered, usize), ExitCode> {
    let loaded = match resolve {
        Some(o) => x_sema::load_program_resolved(paths, o),
        None => x_sema::load_program(paths),
    };
    let p = match loaded {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return Err(ExitCode::from(2));
        }
    };
    let mut errors = p.report.io_errors.len();
    for e in &p.report.io_errors {
        eprintln!("{e}");
    }
    let show = |d: &x_syntax::Diag, file: &str| match to {
        Show::Text => println!("{}", d.render(file)),
        Show::Json => println!("{}", d.render_json(file)),
        Show::Aside => eprintln!("{}", d.render(file)),
    };
    // 警告照样打印，但不挡住降级（diagnostics.md 第 1 节）。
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
        eprintln!("检查发现 {errors} 个错误，没有{what}");
        return Err(ExitCode::from(1));
    }
    let l = x_lower::lower_with(&p, opts);
    for (f, d) in &l.diags {
        errors += 1;
        show(d, &p.world.files[*f].disp);
    }
    for (u, ds) in &l.invalid {
        for d in ds {
            errors += 1;
            show(d, &format!("<降级生成的 {u}>"));
        }
    }
    Ok((p, l, errors))
}

/// `x tools`：检查没有错误时，把每根线的工具说明打印成 JSON（spec/agent.md 第 1 节）。标准输出只有 JSON，
/// 诊断写到标准错误。
fn tools(paths: &[&str]) -> ExitCode {
    let p = match x_sema::load_program(paths) {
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
        errors += usize::from(!fd.diag.is_warning());
        eprintln!("{}", fd.diag.render(&fd.file));
    }
    if errors == 0 {
        for fd in p.hidden_errors() {
            errors += 1;
            eprintln!("{}", fd.diag.render(&fd.file));
        }
    }
    if errors > 0 {
        eprintln!("检查发现 {errors} 个错误，没有生成工具说明");
        return ExitCode::from(1);
    }
    print!("{}", x_lower::tools::document(&x_lower::tools::describe(&p)));
    ExitCode::SUCCESS
}

/// 镜像旁边的工具说明 `单元名.tools.json` 的全部内容；没有工具的线是 `None`。镜像里记着它的摘要
/// （spec/agent.md 第 1 节），所以写进文件的要和交给 `x_codegen::build_with_tools` 的一字不差。
fn tool_doc(u: &x_xir::Unit, described: &[x_lower::tools::StrandTools]) -> Option<String> {
    let st = described.iter().find(|s| s.unit == u.name && s.tools > 0)?;
    Some(format!("{}\n", st.json))
}

/// `x build`：检查、降级都没有错误时，把每个线单元交给后端（`x_codegen::build_with_tools`：xir 0.2 生成 ABI v6，0.1 生成 v5）生成镜像
/// `目录/单元名.xs`。库单元不单独生成：线单元是封闭的，已经带上了用到的函数（spec/xir.md 4.1）。
/// 降级报了 X1101 也不生成：占位的 `fail` 和用户写的 `fail` 在后端看来一样。
fn build(args: &[String]) -> ExitCode {
    let mut seen = Vec::new();
    let Some((args, xir)) = xir_arg(args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let Some((paths, out)) = out_args(&args, &["--locked", "--offline", "--update", "--json"], &mut seen) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let options = x_pack::Options {
        locked: seen.contains(&"--locked"),
        offline: seen.contains(&"--offline"),
        update: seen.contains(&"--update"),
    };
    let json = seen.contains(&"--json");
    let (p, l, errors) = match check_and_lower(&paths, "编译", Some(options), xir, if json { Show::Json } else { Show::Text }) {
        Ok(r) => r,
        Err(code) => return code,
    };
    if errors > 0 {
        eprintln!("降级发现 {errors} 个错误，没有生成镜像");
        return ExitCode::from(1);
    }
    let dir = Path::new(out.unwrap_or("build"));
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("{}: 无法创建目录：{e}", display(dir));
        return ExitCode::from(2);
    }
    let mut images = 0;
    let mut failed = 0;
    let described = x_lower::tools::describe_built(&p);
    for u in l.units.iter().filter(|u| !u.library) {
        let path = dir.join(format!("{}.xs", u.name));
        let doc = tool_doc(u, &described);
        match x_codegen::build_with_tools(u, &path, doc.as_deref().map(str::as_bytes)) {
            Ok(()) => {
                images += 1;
                let mut tools = "null".to_string();
                if !json {
                    println!("{}", display(&path));
                }
                // 工具说明（spec/agent.md 第 1 节）放在镜像旁边；没有工具的线不写。
                if let Some(doc) = &doc {
                    let tp = dir.join(format!("{}.tools.json", u.name));
                    if let Err(e) = std::fs::write(&tp, doc) {
                        eprintln!("{}: 无法写入：{e}", display(&tp));
                        return ExitCode::from(2);
                    }
                    tools = test::esc(&display(&tp));
                }
                if json {
                    // 启动它的程序要按这几样放行，所以一起写出来。
                    let list = |items: Vec<&String>| {
                        items.into_iter().map(|s| test::esc(s)).collect::<Vec<_>>().join(", ")
                    };
                    let s = u.strand.as_ref();
                    // 用户放行的文件夹和程序（fs.md 第 4 节）。
                    let need = |n: &x_xir::Need| {
                        let kind = local_grant(&n.target)?;
                        let (key, optional) = (test::esc(&n.key), n.optional);
                        Some(format!("{{\"key\": {key}, \"kind\": \"{kind}\", \"optional\": {optional}}}"))
                    };
                    let needs: Vec<_> = s.map_or(vec![], |s| s.needs.iter().filter_map(need).collect());
                    println!(
                        "{{\"image\": {}, \"path\": {}, \"tools\": {tools}, \"net\": [{}], \"keys\": [{}], \"listen\": [{}], \"needs\": [{}]}}",
                        test::esc(&u.name),
                        test::esc(&display(&path)),
                        list(s.map_or(vec![], |s| s.nets.iter().map(|n| &n.pattern).collect())),
                        list(s.map_or(vec![], |s| s.keys.iter().map(|k| &k.name).collect())),
                        list(s.map_or(vec![], |s| s.listens.iter().map(|l| &l.addr).collect())),
                        needs.join(", "),
                    );
                }
            }
            Err(e) => {
                failed += 1;
                if json {
                    println!("{{\"failed\": {}, \"message\": {}}}", test::esc(&u.name), test::esc(&format!("{e:#}")));
                } else {
                    println!("{}: 编译失败：{e:#}", u.name);
                }
            }
        }
    }
    if failed > 0 {
        eprintln!("生成了 {images} 个镜像，{failed} 根线编译失败");
        return ExitCode::from(1);
    }
    if images == 0 {
        eprintln!("没有线，没有生成镜像");
    } else {
        eprintln!("生成了 {images} 个镜像，放在 {}", display(dir));
    }
    ExitCode::SUCCESS
}

/// `x lower`：先做完整的检查，没有错误才降级。每个单元写成 `目录/单元名.xir`，或者依次打印出来。
fn lower(args: &[String]) -> ExitCode {
    let Some((args, xir)) = xir_arg(args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let Some((paths, out)) = out_args(&args, &[], &mut Vec::new()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let (_, l, errors) = match check_and_lower(&paths, "降级", None, xir, Show::Text) {
        Ok(r) => r,
        Err(code) => return code,
    };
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
