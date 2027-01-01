//! 同一个小程序，X 和 Go 各写一份，量运行时间、内存峰值、编译时间。用法见 README.md。

mod process;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use process::Used;

/// 一个小程序。`full`、`quick`：两种规模下的 n，按 X 用一两秒、不到半秒来定。
struct Case {
    name: &'static str,
    what: &'static str,
    full: i64,
    quick: i64,
}

const fn case(name: &'static str, what: &'static str, full: i64, quick: i64) -> Case {
    Case { name, what, full, quick }
}

const CASES: &[Case] = &[
    case("loop", "integer loop", 3_000_000, 500_000),
    case("nbody", "floating point (nbody)", 3_000_000, 500_000),
    case("fib", "recursion (fib)", 41, 38),
    case("sieve", "list access (prime sieve)", 20_000_000, 5_000_000),
    case("map_int", "map, integer keys", 2_000_000, 400_000),
    case("map_str", "map, string keys", 10_000_000, 2_000_000),
    case("text", "string building and splitting", 500_000, 100_000),
    case("sort", "sorting", 2_000_000, 300_000),
    case("json", "JSON encode and decode", 200_000, 40_000),
    case("calls", "calls between strands", 1_000_000, 200_000),
    case("together", "parallel `together`", 6_000_000, 2_000_000),
    case("tree", "many small allocations (binary tree)", 100, 20),
    case("map_list", "map of lists, take out, push, put back", 20_000, 5_000),
    case("wrap", "wrapping a tree in a loop", 5_000, 1_500),
    case("fnv", "FNV hash of 1 MB, XOR by arithmetic in X", 20, 5),
];

const USAGE: &str = "\
usage: x_bench [--quick] [--runs N] [--only NAME,NAME] [--bin DIR] [--out FILE]
  --quick      3 to 7 times smaller, 3 runs each, under a minute
  --runs N     runs per program, the smallest result is kept (default 5)
  --only       run only these programs
  --bin DIR    where x and xhost are (default: the build from tools/release/pack.sh, or target/release)
  --out FILE   also write the table to this file (Markdown)";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().map(plain).unwrap_or_default()
}

/// Windows 的 `\\?\` 开头的路径，Go 不认。
fn plain(p: PathBuf) -> PathBuf {
    p.to_str().and_then(|s| s.strip_prefix(r"\\?\")).map(PathBuf::from).unwrap_or(p)
}

fn exe(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// 一种语言跑一个程序的结果，取几遍里最小的。
#[derive(Clone)]
struct Best {
    time: Duration,
    /// 所有线程加起来用的处理器时间。
    cpu: Duration,
    memory: u64,
    output: String,
}

fn best(runs: usize, mut once: impl FnMut() -> Result<Used, String>) -> Result<Best, String> {
    let mut best: Option<Best> = None;
    for _ in 0..runs {
        let u = once()?;
        let b = best.get_or_insert(Best { time: u.time, cpu: u.cpu, memory: u.memory, output: u.output.clone() });
        if b.output != u.output {
            return Err(format!("two runs gave different output: {} and {}", b.output, u.output));
        }
        b.time = b.time.min(u.time);
        b.cpu = b.cpu.min(u.cpu);
        b.memory = b.memory.min(u.memory);
    }
    best.ok_or_else(|| "nothing ran".into())
}

struct Bench {
    bin: PathBuf,
    work: PathBuf,
    here: PathBuf,
}

impl Bench {
    /// 编译一个 X 程序，返回用了多久。
    fn build_x(&self, name: &str) -> Result<Duration, String> {
        let out = self.work.join("x").join(name);
        let _ = std::fs::remove_dir_all(&out);
        let start = Instant::now();
        run(Command::new(exe(&self.bin, "x")).arg("build").arg(self.here.join(format!("x/{name}.x"))).arg("--out").arg(&out).arg("--offline"))?;
        Ok(start.elapsed())
    }

    /// 编译一个 Go 程序。标准库用编译好的，这个程序自己每次重新编译：在副本里加一句不同的注释。
    fn build_go(&self, name: &str, cache: Option<&Path>) -> Result<Duration, String> {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let salt = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let src = self.work.join("go-src");
        for (dir, file) in [("", "go.mod"), ("arg", "arg.go"), (name, "main.go")] {
            let to = src.join(dir);
            std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
            let mut text = std::fs::read_to_string(self.here.join("go").join(dir).join(file)).map_err(|e| e.to_string())?;
            if file.ends_with(".go") {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
                text.push_str(&format!("\n// {now} {salt}\n"));
            }
            std::fs::write(to.join(file), text).map_err(|e| e.to_string())?;
        }
        let mut c = Command::new("go");
        c.current_dir(&src).env("GOARCH", "amd64").env("GOFLAGS", "").env("GOTOOLCHAIN", "local").env("GOPROXY", "off");
        if let Some(dir) = cache {
            c.env("GOCACHE", dir);
        }
        let start = Instant::now();
        run(c.args(["build", "-o"]).arg(exe(&self.work.join("go"), name)).arg(format!("./{name}")))?;
        Ok(start.elapsed())
    }

    fn run_x(&self, name: &str, n: i64) -> Result<Used, String> {
        let mut images: Vec<PathBuf> = std::fs::read_dir(self.work.join("x").join(name)).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "xs")).collect();
        // 提供方先织入，`Bench` 放最后。
        images.sort_by_key(|p| p.to_string_lossy().ends_with(".Bench.xs"));
        let call = format!("{}.run={{\"n\":{n}}}", images.len());
        let mut u = process::run(Command::new(exe(&self.bin, "xhost")).args(&images).arg("--call-json").arg(call))?;
        let line = u.output.lines().find_map(|l| l.split_once(".run = ").map(|(_, v)| v.trim_matches('"').to_string()));
        u.output = line.ok_or_else(|| format!("no result: {}", u.output))?;
        Ok(u)
    }

    fn run_go(&self, name: &str, n: i64) -> Result<Used, String> {
        let mut u = process::run(Command::new(exe(&self.work.join("go"), name)).arg(n.to_string()))?;
        u.output = u.output.trim().to_string();
        Ok(u)
    }
}

/// 运行一条命令，失败时返回它说的话。
fn run(c: &mut Command) -> Result<(), String> {
    let out = c.output().map_err(|e| format!("{}: {e}", c.get_program().to_string_lossy()))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

fn said(c: &mut Command) -> String {
    c.output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

fn ms(d: Duration) -> String {
    let v = d.as_secs_f64() * 1000.0;
    if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") }
}

fn mb(b: u64) -> String {
    format!("{:.0}", b as f64 / 1048576.0)
}

fn ratio(x: f64, go: f64) -> String {
    let r = x / go.max(1e-9);
    if r < 10.0 { format!("{r:.1}") } else { format!("{r:.0}") }
}

fn main() -> ExitCode {
    match command() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn command() -> Result<(), String> {
    let (mut quick, mut runs, mut only, mut bin, mut out) = (false, None, None::<String>, None, None);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(USAGE.to_string());
        match a.as_str() {
            "--quick" => quick = true,
            "--runs" => runs = Some(value()?.parse::<usize>().ok().filter(|n| *n > 0).ok_or(USAGE)?),
            "--only" => only = Some(value()?),
            "--bin" => bin = Some(PathBuf::from(value()?)),
            "--out" => out = Some(PathBuf::from(value()?)),
            _ => return Err(USAGE.into()),
        }
    }
    let runs = runs.unwrap_or(if quick { 3 } else { 5 });
    let root = root();
    let bin = bin.unwrap_or_else(|| {
        let dist = match std::env::var_os("HOME") {
            Some(home) if cfg!(unix) => Path::new(&home).join(".cache/xloom-release/target/x86_64-unknown-linux-gnu/release"),
            _ => root.join("target/dist/x86_64-pc-windows-msvc/release"),
        };
        if exe(&dist, "xhost").exists() { dist } else { root.join("target/release") }
    });
    let b = Bench { bin, work: root.join("target/bench").join(std::env::consts::OS), here: root.join("tools/bench") };
    std::fs::create_dir_all(b.work.join("go")).map_err(|e| e.to_string())?;
    let picked: Vec<&Case> = CASES.iter().filter(|c| only.as_ref().is_none_or(|o| o.split(',').any(|n| n == c.name))).collect();
    if picked.is_empty() {
        return Err(format!("no such program; available: {}", CASES.iter().map(|c| c.name).collect::<Vec<_>>().join(", ")));
    }

    let begin = Instant::now();
    let mut text = String::new();
    let mut line = |s: String| {
        println!("{s}");
        text.push_str(&s);
        text.push('\n');
    };
    line(format!("machine: {}, {} logical cores, {}", process::cpu(), std::thread::available_parallelism().map_or(1, |n| n.get()), std::env::consts::OS));
    line(format!("X: {}; Go: {}", said(Command::new(exe(&b.bin, "x")).arg("--version")), said(Command::new("go").arg("version"))));
    line(format!("size: {}, smallest of {runs} runs each", if quick { "--quick" } else { "full" }));
    line(String::new());

    // 启动的开销单独量，各项的时间都减去它。
    b.build_x("empty")?;
    b.build_go("empty", None)?;
    let x0 = best(runs.max(5), || b.run_x("empty", 1))?;
    let g0 = best(runs.max(5), || b.run_go("empty", 1))?;
    let mut wrong = vec![];
    let mut rows = vec![];
    for c in picked {
        eprint!("{} ", c.name);
        let n = if quick { c.quick } else { c.full };
        let few = if quick { 1 } else { runs.min(3) };
        let bx = (0..few).map(|_| b.build_x(c.name)).collect::<Result<Vec<_>, _>>()?.into_iter().min().unwrap_or_default();
        let bg = (0..few).map(|_| b.build_go(c.name, None)).collect::<Result<Vec<_>, _>>()?.into_iter().min().unwrap_or_default();
        let g = best(runs, || b.run_go(c.name, n))?;
        let x = best(runs, || b.run_x(c.name, n));
        match &x {
            Ok(x) if x.output != g.output => wrong.push(format!("{}: different output, X gave {}, Go gave {}", c.name, x.output, g.output)),
            Ok(_) => {}
            Err(e) => wrong.push(format!("{}: {e}", c.name)),
        }
        rows.push((c, x.ok(), g, bx, bg));
    }
    eprintln!();
    // 开头那几遍要是碰上电脑正忙，下面的都会减多，所以最后再量一次，取小的。
    let less = |a: Best, b: Best| Best { time: a.time.min(b.time), cpu: a.cpu.min(b.cpu), memory: a.memory.min(b.memory), ..a };
    let x0 = less(x0, best(runs.max(5), || b.run_x("empty", 1))?);
    let g0 = less(g0, best(runs.max(5), || b.run_go("empty", 1))?);

    line("| program | X time | Go time | X ÷ Go | X CPU time | Go CPU time | X memory | Go memory | X ÷ Go | X build | Go build |".into());
    line("|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|".into());
    line(format!("| startup (does nothing) | {} | {} | {} | {} | {} | {} | {} | {} | | |", ms(x0.time), ms(g0.time), ratio(x0.time.as_secs_f64(), g0.time.as_secs_f64()), ms(x0.cpu), ms(g0.cpu), mb(x0.memory), mb(g0.memory), ratio(x0.memory as f64, g0.memory as f64)));
    for (c, x, g, bx, bg) in rows {
        let gt = g.time.saturating_sub(g0.time);
        let Some(x) = x else {
            line(format!("| {} | failed | {} | | | {} | | {} | | {} | {} |", c.what, ms(gt), ms(g.cpu), mb(g.memory), ms(bx), ms(bg)));
            continue;
        };
        let xt = x.time.saturating_sub(x0.time);
        line(format!(
            "| {} | {} | {} | **{}** | {} | {} | {} | {} | {} | {} | {} |",
            c.what,
            ms(xt),
            ms(gt),
            ratio(xt.as_secs_f64(), gt.as_secs_f64()),
            ms(x.cpu.saturating_sub(x0.cpu)),
            ms(g.cpu.saturating_sub(g0.cpu)),
            mb(x.memory),
            mb(g.memory),
            ratio(x.memory as f64, g.memory as f64),
            ms(bx),
            ms(bg)
        ));
    }
    line(String::new());
    line("Times are in milliseconds, without startup. Memory is the peak in MB. Build times are in milliseconds; the Go standard library is prebuilt.".into());
    if !quick && only.is_none() {
        let cache = b.work.join("go-cache");
        let _ = std::fs::remove_dir_all(&cache);
        line(format!("First Go build of json, standard library included: {} ms.", ms(b.build_go("json", Some(&cache))?)));
        let _ = std::fs::remove_dir_all(&cache);
    }
    println!("finished in {} seconds", begin.elapsed().as_secs());
    if let Some(out) = out {
        std::fs::write(&out, text).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("\n")) }
}
