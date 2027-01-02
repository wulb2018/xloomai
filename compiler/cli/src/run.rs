//! `x run`：编译并运行（spec/run.md）。镜像放在临时目录，用 `xhost --control` 启动，
//! 命令行上的 `名字=值` 按工具说明换成 JSON。

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use crate::json::{self, Json};
use crate::test::esc;
use crate::{check_and_lower, display, Show};

/// 原样交给宿主的选项，每个后面跟一个值。
pub(crate) const FOR_HOST: &[&str] = &[
    "--stack", "--memory",
    "--allow-net", "--allow-key", "--allow-read", "--allow-write", "--allow-program", "--allow-project",
    "--allow-manage", "--allow-reweave", "--allow-insert", "--allow-console", "--allow-env", "--key-group", "--listen", "--state", "--versions", "--wait-ms",
];

#[derive(Default)]
struct Args {
    path: String,
    tool: Option<String>,
    given: Vec<String>,
    /// `--` 后面的：交给程序的参数。没有写 `--` 时是 `None`。
    program: Option<Vec<String>>,
    host: Vec<String>,
    keep: Vec<String>,
    yes: bool,
    json: bool,
    pack: x_pack::Options,
}

/// 参数不对时返回原因；空的原因表示没有写路径，打印用法就行。
fn read_args(args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut names = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let value = || args.get(i + 1).cloned().ok_or(format!("{a} needs a value after it"));
        match a {
            _ if FOR_HOST.contains(&a) => {
                if matches!(a, "--stack" | "--memory") {
                    x_seal::size(a, args.get(i + 1).map_or("", String::as_str))?;
                }
                out.host.extend([a.to_string(), value()?]);
                i += 1;
            }
            "--keep-tool" => {
                out.keep.push(value()?);
                i += 1;
            }
            "--" => {
                out.program = Some(args[i + 1..].to_vec());
                break;
            }
            "--yes" => out.yes = true,
            "--json" => out.json = true,
            "--locked" => out.pack.locked = true,
            "--offline" => out.pack.offline = true,
            _ if a.starts_with("--") && names.len() < 2 => return Err(format!("there is no option {a}")),
            _ => names.push(a.to_string()),
        }
        i += 1;
    }
    let mut names = names.into_iter();
    out.path = names.next().ok_or("")?;
    out.tool = names.next();
    out.given = names.collect();
    if out.program.is_some() {
        if let Some(tool) = &out.tool {
            return Err(format!("`{tool}` and `--` cannot be used together: name a tool to call it once, or use `--` to pass arguments to the program"));
        }
        if !out.keep.is_empty() {
            return Err("`--keep-tool` cannot be used with `--`".into());
        }
    }
    if out.tool.is_some() && !out.keep.is_empty() {
        return Err("--keep-tool keeps a tool running, so it cannot be used with a tool that is called once".into());
    }
    Ok(out)
}

/// 一个工具，说明来自 spec/agent.md 第 1 节的 JSON。
struct Tool {
    strand: String,
    name: String,
    about: String,
    /// 参数名和它的 Schema，按声明的顺序。
    params: Vec<(String, Json)>,
    required: Vec<String>,
    /// 返回 `Result`：`{"ok": …}` 或者 `{"err": …}`。
    fallible: bool,
}

fn tools_of(strand: &str, described: &Json) -> Vec<Tool> {
    let one = |t: &Json| {
        let text = |k: &str| t.get(k).and_then(Json::str).unwrap_or("").to_string();
        let input = t.get("input_schema");
        let params = match input.and_then(|s| s.get("properties")) {
            Some(Json::Obj(ps)) => ps.clone(),
            _ => Vec::new(),
        };
        let required = input.and_then(|s| s.get("required")).map_or(vec![], |r| r.arr().iter().filter_map(|x| x.str().map(String::from)).collect());
        let has = |s: &Json, k: &str| matches!(s.get("properties"), Some(Json::Obj(ps)) if ps.len() == 1 && ps[0].0 == k);
        let fallible = matches!(t.get("output_schema").and_then(|s| s.get("anyOf")).map(Json::arr), Some([a, b]) if has(a, "ok") && has(b, "err"));
        Tool { strand: strand.to_string(), name: text("name"), about: text("description"), params, required, fallible }
    };
    described.get("tools").map_or(vec![], |ts| ts.arr().iter().map(one).collect())
}

/// 按 `工具`、`线.工具` 或者 `包.线.工具` 找。
fn find<'a>(tools: &'a [Tool], name: &str) -> Result<&'a Tool, String> {
    let fits = |t: &&Tool| match name.rsplit_once('.') {
        None => t.name == name,
        Some((s, n)) => n == t.name && (t.strand == s || t.strand.ends_with(&format!(".{s}"))),
    };
    let hits: Vec<&Tool> = tools.iter().filter(fits).collect();
    let full = |ts: &[&Tool]| ts.iter().map(|t| format!("{}.{}", t.strand, t.name)).collect::<Vec<_>>().join(", ");
    match hits[..] {
        [one] => Ok(one),
        [] if tools.is_empty() => Err("this program has no tools".into()),
        [] => Err(format!("there is no tool named `{name}`; the tools are: {}", full(&tools.iter().collect::<Vec<_>>()))),
        _ => Err(format!("several strands have `{name}`; write more of the name: {}", full(&hits))),
    }
}

/// `名字=值`、按顺序写的值，或者一整个 JSON 对象，换成调用用的参数。
fn arguments(tool: &Tool, given: &[String]) -> Result<Json, String> {
    if let [one] = given {
        if one.trim_start().starts_with('{') {
            return match json::parse(one) {
                Some(j @ Json::Obj(_)) => Ok(j),
                _ => Err(format!("the arguments are not valid JSON: {one}")),
            };
        }
    }
    let names = || match tool.params.len() {
        0 => "it takes no arguments".to_string(),
        _ => format!("its parameters are: {}", tool.params.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")),
    };
    let mut out: Vec<(String, Json)> = Vec::new();
    for g in given {
        let named = g.split_once('=').filter(|(n, _)| !n.is_empty() && n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'));
        let (name, text) = match named {
            Some((n, v)) => (n, v),
            None => match tool.params.iter().find(|(n, _)| out.iter().all(|(o, _)| o != n)) {
                Some((n, _)) => (n.as_str(), g.as_str()),
                None => return Err(format!("argument `{g}` is one too many; {}", names())),
            },
        };
        let Some((_, schema)) = tool.params.iter().find(|(n, _)| n == name) else {
            return Err(format!("there is no parameter named `{name}`; {}", names()));
        };
        if out.iter().any(|(n, _)| n == name) {
            return Err(format!("argument `{name}` is given twice"));
        }
        out.push((name.to_string(), value(schema, text)));
    }
    let missing: Vec<&str> = tool.required.iter().filter(|r| out.iter().all(|(n, _)| n != *r)).map(String::as_str).collect();
    if !missing.is_empty() {
        return Err(format!("missing arguments: {}", missing.join(", ")));
    }
    Ok(Json::Obj(out))
}

/// 参数要的是文字时原样用；别的当 JSON 读，读不出来也当文字交给宿主，由它说哪里不对。
fn value(schema: &Json, text: &str) -> Json {
    fn takes(s: &Json, kind: &str) -> bool {
        s.get("type").and_then(Json::str) == Some(kind) || s.get("anyOf").is_some_and(|a| a.arr().iter().any(|s| takes(s, kind)))
    }
    // 又能是文字又能是对象的（有的分支带数据的选择），看开头。
    let compound = text.starts_with('{') && takes(schema, "object") || text.starts_with('[') && takes(schema, "array");
    if takes(schema, "string") && !compound {
        return Json::Str(text.to_string());
    }
    json::parse(text).unwrap_or_else(|| Json::Str(text.to_string()))
}

/// 一行命令拆成几段：空格隔开，有空格的值用双引号括起来。反斜杠就是反斜杠，Windows 的路径可以照写。
/// 值以 `[`、`{` 开头时是 JSON，到配对的括号为止，里面的空格和引号原样留着。
fn split(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line.trim_start();
    while !rest.is_empty() {
        let mut word = String::new();
        let mut start = true;
        while let Some(c) = rest.chars().next().filter(|c| !c.is_whitespace()) {
            let (text, used) = match c {
                '"' if start => {
                    let inner = &rest[1..];
                    let end = inner.find('"').unwrap_or(inner.len());
                    (&inner[..end], (end + 2).min(rest.len()))
                }
                '[' | '{' if start => {
                    let end = bracket_end(rest);
                    (&rest[..end], end)
                }
                _ => (&rest[..c.len_utf8()], c.len_utf8()),
            };
            word.push_str(text);
            rest = &rest[used..];
            start = c == '=' && !word[..word.len() - 1].contains('=');
        }
        out.push(word);
        rest = rest.trim_start();
    }
    out
}

/// 开头的括号在哪里配对结束。没有配对时到末尾。
fn bracket_end(s: &str) -> usize {
    let (mut depth, mut quoted, mut skip) = (0, false, false);
    for (i, c) in s.char_indices() {
        match c {
            _ if skip => skip = false,
            '\\' if quoted => skip = true,
            '"' => quoted = !quoted,
            '[' | '{' if !quoted => depth += 1,
            ']' | '}' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
    }
    s.len()
}

/// 这根线会不会装别的线（`reweave { insert ... }`）。
fn inserts(u: &x_xir::Unit) -> bool {
    let mut ops = u.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts).map(|i| &i.op);
    ops.any(|op| matches!(op, x_xir::Op::Host(x_xir::Host::Plug { inserts, .. }) if inserts.contains(&true)))
}

/// 程序要用、但命令行上没有放行的东西，一行一样。`console`：直接得到标准输入输出的依赖；没有 `start` 时谁也得不到，是空。
pub(crate) fn not_allowed(units: &[&x_xir::Unit], host: &[String], console: Option<&[String]>) -> Vec<String> {
    let has = |flag: &str, start: &str| host.chunks(2).any(|p| p[0] == flag && p[1].starts_with(start));
    let mut out = Vec::new();
    for u in units {
        let Some(s) = &u.strand else { continue };
        for n in s.nets.iter().filter(|n| !host.chunks(2).any(|p| p[0] == "--allow-net" && p[1] == n.pattern)) {
            out.push(format!("--allow-net {}", n.pattern));
        }
        for k in s.keys.iter().filter(|k| !has("--allow-key", &format!("{}={}", u.name, k.name))) {
            out.push(format!("--allow-key {}={}", u.name, k.name));
        }
        for n in &s.needs {
            let at = format!("{}.{}=", u.name, n.key);
            match crate::local_grant(&n.target) {
                Some("folder") if !has("--allow-read", &at) && !has("--allow-write", &at) => {
                    out.push(format!("--allow-read {at}FOLDER (or --allow-write to change files)"));
                }
                Some("program") if !has("--allow-program", &at) => out.push(format!("--allow-program {at}FULL_PATH_OF_THE_PROGRAM")),
                _ => {}
            }
            // 第一批系统接口（run.md 3.2）。构建清单里没有它们，所以不放进 `local_grant`。
            let plain = format!("{}.{}", u.name, n.key);
            match n.target.as_str() {
                CONSOLE | TERMINAL if console.is_some_and(|c| !c.contains(&plain)) && !has("--allow-console", &plain) => out.push(format!("--allow-console {plain}")),
                "std.os.Environment" if !has("--allow-env", &at) => out.push(format!("--allow-env {at}NAME,NAME")),
                "std.os.Files" | "std.os.Directory" if !has("--allow-read", &at) && !has("--allow-write", &at) => {
                    out.push(format!("--allow-read {at}FOLDER (or --allow-write to change files)"));
                }
                "std.os.Changes" if !has("--allow-read", &at) => out.push(format!("--allow-read {at}FOLDER")),
                "std.os.Sessions" if !has("--allow-program", &at) => out.push(format!("--allow-program {at}FULL_PATH_OF_THE_PROGRAM")),
                _ => {}
            }
        }
        let at = format!("{}=", u.name);
        if inserts(u) && !has("--allow-insert", &at) {
            out.push(format!("--allow-insert {at}FOLDER_WITH_PLUGINS"));
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|l| seen.insert(l.clone()));
    out
}

const TERMINAL: &str = "std.cli.Terminal";
const CONSOLE: &str = "std.system.Console";

/// 命令行程序：从哪个工具开始，哪些依赖直接得到终端。
pub(crate) struct Program {
    /// `编号.工具`，编号从 1 起，是镜像的顺序。
    pub(crate) at: String,
    /// `线全名.键`。
    console: Vec<String>,
}

impl Program {
    /// 根包自动放行，但不重复命令行已经写过的。
    pub(crate) fn automatic(&self, host: &[String]) -> Vec<String> {
        let asked = |at: &String| host.chunks_exact(2).any(|p| p[0] == "--allow-console" && p[1] == *at);
        self.console.iter().filter(|at| !asked(at)).cloned().collect()
    }
}

pub(crate) fn show_missing(missing: &[String]) {
    if !missing.is_empty() {
        eprintln!("this program also needs the following, which does not work until it is allowed; to allow it add:");
        missing.iter().for_each(|m| eprintln!("  {m}"));
    }
}

/// 根包的 `start`（run.md 第 3 节）。根包自己的线直接得到终端，依赖包里的要用户放行。
pub(crate) fn program(p: &x_sema::Program, units: &[&x_xir::Unit]) -> Option<Program> {
    let w = &p.world;
    let (module, strand, tool) = x_sema::start::target(w)?;
    let full = format!("{}.{strand}", x_lower::layout::sym(module));
    let at = format!("{}.{tool}", units.iter().position(|u| u.name == full)? + 1);
    let own: Vec<String> = w.packages.iter().filter(|pk| pk.is_root).flat_map(|pk| pk.modules.values()).map(|&m| x_lower::layout::sym(&w.modules[m].name)).collect();
    let mine = units.iter().filter(|u| u.name.rsplit_once('.').is_some_and(|(m, _)| own.iter().any(|o| o == m)));
    let console = mine.filter_map(|u| Some((u, u.strand.as_ref()?))).flat_map(|(u, s)| {
        s.needs.iter().filter(|n| matches!(n.target.as_str(), TERMINAL | CONSOLE)).map(|n| format!("{}.{}", u.name, n.key)).collect::<Vec<_>>()
    });
    Some(Program { at, console: console.collect() })
}

/// 程序运行时按 Ctrl-C，由宿主拆出全部的线再退出，这里等它，好删掉临时的镜像、交出它的退出码。
/// 在启动宿主以后调用，宿主不会继承。
fn leave_ctrl_c_to_host() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
        }
        /// 0 是 Ctrl-C，1 是 Ctrl-Break。关窗口、注销照系统的规定退出。
        unsafe extern "system" fn ignore(event: u32) -> i32 {
            i32::from(event <= 1)
        }
        // SAFETY: 签名照 Windows 的文档，处理函数是静态的，不碰任何数据。
        unsafe { SetConsoleCtrlHandler(Some(ignore), 1) };
    }
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn signal(number: i32, handler: usize) -> usize;
        }
        const SIGINT: i32 = 2;
        const SIG_IGN: usize = 1;
        // SAFETY: 只把 SIGINT 设成忽略，不装处理函数。
        unsafe { signal(SIGINT, SIG_IGN) };
    }
}

/// 放镜像的临时目录，用完删掉。
pub(crate) struct Images(pub(crate) PathBuf);

impl Images {
    pub(crate) fn new() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("x-images-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: cannot create the directory: {e}", display(&dir)))?;
        Ok(Self(dir))
    }
}

impl Drop for Images {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

enum Msg {
    Host(Json),
    HostEnd,
    Line(String),
    InputEnd,
}

/// 等用户点头的事。
enum Ask {
    Draft(u64),
    Approval(u64),
}

struct Session {
    child: Child,
    to: ChildStdin,
    from: Receiver<Msg>,
    next: u64,
}

impl Session {
    fn send(&mut self, op: &str, rest: &str) -> u64 {
        self.next += 1;
        let id = self.next;
        // 宿主已经退出时写不进去，读的那一边会得到 `HostEnd`。
        let _ = writeln!(self.to, "{{\"id\": {id}, \"op\": \"{op}\"{rest}}}").and_then(|()| self.to.flush());
        id
    }

    fn call(&mut self, t: &Tool, args: &Json) -> u64 {
        self.send("call", &format!(", \"strand\": {}, \"tool\": {}, \"args\": {}", esc(&t.strand), esc(&t.name), args.dump()))
    }

    fn decide(&mut self, ask: Ask, yes: bool) -> u64 {
        match ask {
            Ask::Draft(d) => self.send(if yes { "approve" } else { "discard" }, &format!(", \"draft\": {d}")),
            Ask::Approval(r) => self.send("answer", &format!(", \"request\": {r}, \"allow\": {yes}")),
        }
    }

    /// 请宿主拆出全部的线再退出。它自己最多等 5 秒。
    fn stop(mut self) -> bool {
        self.send("stop", "");
        let end = Instant::now() + Duration::from_secs(8);
        drop(self.to);
        loop {
            match self.child.try_wait() {
                Ok(Some(s)) => return s.success(),
                Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    return false;
                }
            }
        }
    }
}

/// 给人看的样子：文字不带引号，别的是 JSON。
fn plain(v: &Json) -> String {
    v.str().map_or_else(|| v.dump(), str::to_string)
}

/// 打印工具的结果。返回算不算成功。
fn show(tool: &Tool, v: &Json, json: bool) -> bool {
    let failed = tool.fallible.then(|| v.get("err")).flatten();
    if json {
        println!("{}", v.dump());
        return failed.is_none();
    }
    if let Some(e) = failed {
        eprintln!("failed: {}", plain(e));
        return false;
    }
    match if tool.fallible { v.get("ok").unwrap_or(v) } else { v } {
        Json::Null => eprintln!("done"),
        v => println!("{}", plain(v)),
    }
    true
}

/// 宿主自己说的事。返回要用户点头的。
fn event(j: &Json, ready: bool) -> Option<Ask> {
    let text = |k: &str| j.get(k).map_or(String::new(), plain);
    match j.get("event").and_then(Json::str)? {
        "fault" if j.get("strand").and_then(Json::str).is_none() => eprintln!("cannot start: {}", text("reason")),
        "fault" => eprintln!("{} has a problem: {}", text("strand"), text("reason")),
        "active" if ready => eprintln!("{} is running again", text("strand")),
        "listening" => eprintln!("{} is waiting for requests at http://{}", text("strand"), text("address")),
        "returned" => eprintln!("{}.{} ended by itself and returned {}", text("strand"), text("tool"), text("value")),
        "approval" => {
            eprintln!("{} wants to switch to a version with more permissions:", text("by"));
            for s in j.get("strands").map_or(&[][..], Json::arr) {
                let adds: Vec<String> = s.get("adds").map_or(vec![], |a| a.arr().iter().map(plain).collect());
                eprintln!("  {} also asks for: {}", s.get("strand").map_or(String::new(), plain), adds.join(", "));
            }
            return j.get("request").and_then(Json::u64).map(Ask::Approval);
        }
        _ => {}
    }
    None
}

fn prompt(text: &str) {
    if std::io::stdin().is_terminal() {
        eprint!("{text}");
        let _ = std::io::stderr().flush();
    }
}

fn is_yes(line: &str) -> bool {
    matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes" | "是" | "同意")
}

/// 直接问终端前的人；没有终端时当作不同意。
fn ask_now() -> bool {
    if !std::io::stdin().is_terminal() {
        return false;
    }
    prompt("approve? (y/N) ");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).is_ok() && is_yes(&line)
}

/// 读到的每一行交出去，读完交一个 `end`。
fn read_lines(from: impl std::io::Read + Send + 'static, to: Sender<Msg>, one: fn(String) -> Option<Msg>, end: Msg) {
    std::thread::spawn(move || {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        while matches!(from.read_until(b'\n', &mut line), Ok(n) if n > 0) {
            if let Some(m) = one(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']).to_string()) {
                if to.send(m).is_err() {
                    return;
                }
            }
            line.clear();
        }
        let _ = to.send(end);
    });
}

pub fn run(args: &[String]) -> Option<ExitCode> {
    let args = match read_args(args) {
        Ok(a) => a,
        Err(why) if why.is_empty() => return None,
        Err(why) => {
            eprintln!("{why}");
            return Some(ExitCode::from(2));
        }
    };
    Some(match start(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(code) => code,
    })
}

pub(crate) fn host() -> Result<PathBuf, String> {
    let name = format!("xhost{}", std::env::consts::EXE_SUFFIX);
    let xhost = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(&name))).filter(|p| p.is_file());
    xhost.ok_or_else(|| format!("cannot find the host {name} (it should be in the same directory as x)"))
}

fn start(args: &Args) -> Result<bool, ExitCode> {
    let bad = |why: String| {
        eprintln!("{why}");
        ExitCode::from(2)
    };
    let xhost = host().map_err(bad)?;

    let xir = x_lower::Options { xir: x_xir::Version::V0_2, ..Default::default() };
    let (p, l, errors) = check_and_lower(&[&args.path], "run", Some(args.pack), xir, Show::Aside)?;
    if errors > 0 {
        eprintln!("lowering found {}, so nothing was run", crate::many(errors, "error"));
        return Err(ExitCode::from(1));
    }
    let units: Vec<&x_xir::Unit> = l.units.iter().filter(|u| !u.library).collect();
    if units.is_empty() {
        return Err(bad(format!("there are no strands in {}, so there is nothing to run", args.path)));
    }
    let described = x_lower::tools::describe_built(&p);
    let program = if args.tool.is_none() && args.keep.is_empty() { program(&p, &units) } else { None };
    if args.program.is_some() && program.is_none() {
        return Err(bad("this is not a command-line program, so it takes no arguments after `--`; add `start Strand.tool` to x.pack (spec/run.md section 3)".into()));
    }
    if program.is_some() && (args.yes || args.json) {
        return Err(bad("`--yes` and `--json` are for calling one tool; write them after `--` if they belong to the program".into()));
    }
    let tools: Vec<Tool> = described.iter().filter_map(|s| Some(tools_of(&s.unit, &json::parse(&s.json)?))).flatten().collect();
    // 名字和参数写错时，不用等编译完再说。
    let wanted = match &args.tool {
        Some(name) => {
            let t = find(&tools, name).map_err(bad)?;
            Some((t, arguments(t, &args.given).map_err(|e| bad(format!("{}: {e}", t.name)))?))
        }
        None => None,
    };
    let mut keep = Vec::new();
    for k in &args.keep {
        let parts = split(k);
        let t = find(&tools, parts.first().map_or("", String::as_str)).map_err(bad)?;
        let given = arguments(t, &parts[1..]).map_err(|e| bad(format!("{}: {e}", t.name)))?;
        let at = units.iter().position(|u| u.name == t.strand).unwrap_or(0) + 1;
        keep.extend(["--keep-tool".to_string(), format!("{at}.{}={}", t.name, given.dump())]);
    }

    let images = Images::new().map_err(bad)?;
    let mut paths = Vec::new();
    for u in &units {
        paths.push(image(&images.0, u, &described).map_err(|e| {
            eprintln!("{e}");
            ExitCode::from(1)
        })?);
    }
    let console = program.as_ref().map(|s| s.automatic(&args.host)).unwrap_or_default();
    if program.is_none() && args.host.iter().step_by(2).any(|h| h == "--allow-console") {
        return Err(bad("--allow-console only works for a package with start in x.pack, or with xhost itself: without start the terminal carries the commands (spec/run.md section 3)".into()));
    }
    let missing = not_allowed(&units, &args.host, program.is_some().then_some(&console[..]));
    show_missing(&missing);

    if let Some(s) = program {
        let mut cmd = Command::new(xhost);
        cmd.args(&args.host).args(console.iter().flat_map(|at| ["--allow-console", at]));
        cmd.args(&paths).args(["--start", &s.at, "--"]).args(args.program.iter().flatten());
        let mut child = cmd.spawn().map_err(|e| bad(format!("cannot start the host: {e}")))?;
        leave_ctrl_c_to_host();
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(1);
        drop(images);
        return Err(ExitCode::from(u8::try_from(code).unwrap_or(1)));
    }

    let mut cmd = Command::new(xhost);
    cmd.arg("--control").args(&args.host).args(&paths).args(&keep);
    let serves = wanted.is_none() && (!keep.is_empty() || units.iter().any(|u| u.strand.as_ref().is_some_and(|s| !s.listens.is_empty())));
    if serves {
        cmd.arg("--serve");
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|e| bad(format!("cannot start the host: {e}")))?;
    let (Some(to), Some(out)) = (child.stdin.take(), child.stdout.take()) else { return Err(ExitCode::from(2)) };
    let (send, from) = channel();
    read_lines(out, send.clone(), |l| json::parse(&l).map(Msg::Host), Msg::HostEnd);
    let mut s = Session { child, to, from, next: 0 };

    loop {
        match s.from.recv() {
            Ok(Msg::Host(j)) => {
                if j.get("event").and_then(Json::str) == Some("ready") {
                    break;
                }
                event(&j, false);
            }
            _ => {
                let _ = s.child.wait();
                return Ok(false);
            }
        }
    }
    // 宿主已经把镜像读进内存，现在就删：按 Ctrl+C 结束时没有机会删。
    drop(images);
    match wanted {
        Some((tool, given)) => Ok(once(s, tool, &given, args)),
        None => Ok(talk(s, &tools, args, serves, send)),
    }
}

/// 编译一根线，工具说明照 `x build` 的样子放在旁边（宿主检查参数时要用）。
pub(crate) fn image(dir: &Path, u: &x_xir::Unit, described: &[x_lower::tools::StrandTools]) -> Result<PathBuf, String> {
    let path = dir.join(format!("{}.xs", u.name));
    let doc = crate::tool_doc(u, described);
    x_codegen::build_with_tools(u, &path, doc.as_deref().map(str::as_bytes)).map_err(|e| format!("{}: compiling failed: {e:#}", u.name))?;
    if let Some(doc) = doc {
        let at = dir.join(format!("{}.tools.json", u.name));
        std::fs::write(&at, doc).map_err(|e| format!("{}: cannot write: {e}", display(&at)))?;
    }
    Ok(path)
}

/// 调用一次就结束。
fn once(mut s: Session, tool: &Tool, given: &Json, args: &Args) -> bool {
    let mut waiting = s.call(tool, given);
    let mut deciding = None;
    let good = loop {
        let j = match s.from.recv() {
            Ok(Msg::Host(j)) => j,
            _ => {
                eprintln!("the host stopped without a result");
                break false;
            }
        };
        if let Some(ask) = event(&j, true) {
            let yes = args.yes || ask_now();
            s.decide(ask, yes);
        }
        if j.get("id").and_then(Json::u64) != Some(waiting) {
            continue;
        }
        if let Some(e) = j.get("error") {
            eprintln!("{}", plain(e));
            break false;
        }
        if let Some(yes) = deciding {
            if yes {
                eprintln!("done");
            } else {
                eprintln!("not carried out; to approve directly add --yes");
            }
            break yes;
        }
        let ok = j.get("ok").unwrap_or(&Json::Null);
        let Some(draft) = j.get("draft").and_then(Json::u64) else { break show(tool, ok, args.json) };
        eprintln!("about to do this, and only after you approve:");
        println!("{}", if args.json { ok.dump() } else { plain(ok) });
        let yes = args.yes || ask_now();
        deciding = Some(yes);
        waiting = s.decide(Ask::Draft(draft), yes);
    };
    s.stop() && good
}

/// 一直运行，一行一个命令。
fn talk(mut s: Session, tools: &[Tool], args: &Args, serves: bool, send: Sender<Msg>) -> bool {
    if tools.is_empty() {
        eprintln!("running; type exit to quit");
    } else {
        eprintln!("running; the tools are:");
        for t in tools {
            let ps: Vec<String> = t.params.iter().map(|(n, _)| if t.required.contains(n) { n.clone() } else { format!("[{n}]") }).collect();
            eprintln!("  {} {}  {}", t.name, ps.join(" "), t.about.lines().next().unwrap_or(""));
        }
        let first = &tools[0];
        let ps: Vec<String> = first.params.iter().take(2).map(|(n, _)| format!(" {n}=…")).collect();
        eprintln!("to call a tool type its name and arguments, such as {}{}; type exit to quit", first.name, ps.concat());
    }
    read_lines(std::io::stdin(), send, |l| Some(Msg::Line(l)), Msg::InputEnd);
    prompt("> ");
    let mut lines: VecDeque<String> = VecDeque::new();
    let mut asks: VecDeque<Ask> = VecDeque::new();
    // 一次做一件，结果按写下来的顺序出来。
    enum Pending<'a> {
        Call(&'a Tool),
        // 批准和放弃也是异步请求。收到对应回执，这行命令才结束。
        Draft(bool),
    }
    let mut doing: Option<(u64, Pending<'_>)> = None;
    let (mut ended, mut leave) = (false, false);
    loop {
        // 输入完了：有网络服务或者常驻工具就接着运行，没有就做完手里的再停。
        if doing.is_none() && lines.is_empty() && (leave || ended && !serves) {
            return s.stop();
        }
        match s.from.recv() {
            Err(_) | Ok(Msg::HostEnd) => {
                eprintln!("the host stopped");
                let _ = s.child.wait();
                return false;
            }
            Ok(Msg::InputEnd) => ended = true,
            Ok(Msg::Line(_)) if leave => {}
            Ok(Msg::Line(line)) => lines.push_back(line),
            Ok(Msg::Host(j)) => {
                if let Some(ask) = event(&j, true) {
                    asks.push_back(ask);
                    prompt("approve? (y/N) ");
                }
                let error = j.get("error").map(plain);
                let reply = j.get("id").and_then(Json::u64);
                match doing.take_if(|(id, _)| reply == Some(*id)) {
                    None => error.iter().for_each(|e| eprintln!("{e}")),
                    Some((_, Pending::Draft(yes))) => {
                        if let Some(e) = error {
                            eprintln!("{e}");
                        } else {
                            eprintln!("{}", if yes { "approved" } else { "not carried out" });
                        }
                        prompt(if asks.is_empty() { "> " } else { "approve? (y/N) " });
                    }
                    Some((_, Pending::Call(tool))) => {
                        let ok = j.get("ok").unwrap_or(&Json::Null);
                        match (error, j.get("draft").and_then(Json::u64)) {
                            (Some(e), _) => eprintln!("{e}"),
                            (None, None) => {
                                show(tool, ok, args.json);
                            }
                            (None, Some(d)) => {
                                eprintln!("about to do this, and only after you approve:");
                                println!("{}", if args.json { ok.dump() } else { plain(ok) });
                                asks.push_back(Ask::Draft(d));
                            }
                        }
                        prompt(if asks.is_empty() { "> " } else { "approve? (y/N) " });
                    }
                }
            }
        }
        // 要点头的事先问，下一行就是回答；没有下一行了就当作不同意。
        while !asks.is_empty() && (args.yes || !lines.is_empty() || ended) {
            let answer = if args.yes { None } else { lines.pop_front() };
            let yes = args.yes || answer.as_deref().is_some_and(is_yes);
            // 不回答，直接要走。
            if answer.is_some_and(|l| l.trim() == "exit") {
                lines.clear();
                leave = true;
            }
            if let Some(ask) = asks.pop_front() {
                let draft = matches!(ask, Ask::Draft(_));
                let id = s.decide(ask, yes);
                if draft {
                    doing = Some((id, Pending::Draft(yes)));
                    continue;
                }
                // 换线确认可以发生在工具或草稿执行中，不能覆盖原来的等待编号。
            }
            eprintln!("{}", if yes { "approved" } else { "not carried out" });
            prompt("> ");
        }
        while doing.is_none() && asks.is_empty() {
            let Some(line) = lines.pop_front() else { break };
            let parts = split(&line);
            match parts.first().map(String::as_str) {
                None => {}
                Some("exit") if find(tools, "exit").is_err() => {
                    lines.clear();
                    leave = true;
                    break;
                }
                Some(name) => match find(tools, name).and_then(|t| Ok((t, arguments(t, &parts[1..])?))) {
                    Ok((t, given)) => {
                        doing = Some((s.call(t, &given), Pending::Call(t)));
                        break;
                    }
                    Err(why) => eprintln!("{why}"),
                },
            }
            prompt("> ");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool() -> Tool {
        let described = json::parse(
            r#"{"tools": [{"name": "add", "description": "记一笔。", "input_schema": {"properties": {
                "note": {"type": "string"}, "amount": {"type": "integer"},
                "when": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "tags": {"type": "array", "items": {"type": "string"}}},
                "required": ["note", "amount"]}, "output_schema": {"type": "null"}}]}"#,
        );
        tools_of("ledger.Ledger", &described.unwrap()).remove(0)
    }

    /// 会装插件的线，没有放行目录时要列出来；只拆出的不用。
    #[test]
    fn inserting_needs_a_folder() {
        let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/xir-examples/plug.xir")).expect("能读文件");
        let (unit, ds) = x_xir::check(&src);
        assert!(ds.is_empty(), "{ds:?}");
        let want = format!("--allow-insert {}=FOLDER_WITH_PLUGINS", unit.name);
        assert_eq!(not_allowed(&[&unit], &[], None), [want]);
        let given = ["--allow-insert".to_string(), format!("{}=D:/plugins", unit.name)];
        assert!(not_allowed(&[&unit], &given, None).is_empty());
        let (retire, _) = x_xir::check(&src.replace("[retire, insert]", "[retire, retire]"));
        assert!(not_allowed(&[&retire], &[], None).is_empty());
    }

    fn args(line: &str) -> Result<String, String> {
        arguments(&tool(), &split(line)[1..]).map(|j| j.dump())
    }

    #[test]
    fn words_become_typed_arguments() {
        assert_eq!(args(r#"add note="午 饭" amount=30"#).unwrap(), r#"{"note": "午 饭", "amount": 30}"#);
        // 要文字的参数，写数字、写反斜杠都还是文字。
        assert_eq!(args(r"add note=12 amount=1 when=D:\a").unwrap(), r#"{"note": "12", "amount": 1, "when": "D:\\a"}"#);
        assert_eq!(args("add a 1 when=[1]").unwrap(), r#"{"note": "a", "amount": 1, "when": "[1]"}"#);
        // 按顺序写；值里有等号也不会当成名字。
        assert_eq!(args("add https://a?b=c 3").unwrap(), r#"{"note": "https://a?b=c", "amount": 3}"#);
        assert_eq!(args(r#"add {"note": "a b", "amount": 1}"#).unwrap(), r#"{"note": "a b", "amount": 1}"#);
        assert_eq!(args(r#"add a 1 tags=["x y", "]"]"#).unwrap(), r#"{"note": "a", "amount": 1, "tags": ["x y", "]"]}"#);
    }

    #[test]
    fn wrong_arguments_are_explained() {
        assert_eq!(args("add note=a").unwrap_err(), "missing arguments: amount");
        assert_eq!(args("add nota=a amount=1").unwrap_err(), "there is no parameter named `nota`; its parameters are: note, amount, when, tags");
        assert_eq!(args("add note=a note=b").unwrap_err(), "argument `note` is given twice");
        assert_eq!(args("add a 1 b [] c").unwrap_err(), "argument `c` is one too many; its parameters are: note, amount, when, tags");
        assert_eq!(args("add {bad").unwrap_err(), "the arguments are not valid JSON: {bad");
    }

    #[test]
    fn tools_are_found_by_short_names() {
        let mut two = vec![tool(), tool()];
        two[1].strand = "bank.Ledger".into();
        assert!(find(&two[..1], "add").is_ok() && find(&two, "bank.Ledger.add").is_ok());
        assert_eq!(find(&two, "Ledger.add").err().unwrap(), "several strands have `Ledger.add`; write more of the name: ledger.Ledger.add, bank.Ledger.add");
        assert_eq!(find(&two[..1], "del").err().unwrap(), "there is no tool named `del`; the tools are: ledger.Ledger.add");
    }
}
