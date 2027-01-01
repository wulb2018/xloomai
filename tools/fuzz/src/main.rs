//! 把好的 X 代码随意弄坏，看编译器会不会崩溃、卡住、吃光内存、说错位置。用法见 README.md。

mod gen;
mod judge;
mod shrink;

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

const USAGE: &str = "usage (in the repository root):
  x_fuzz run [--seconds N] [--seed N] [--jobs N]   try random cases, results go to target/fuzz/found/
  x_fuzz case SEED NUMBER [--out FILE]             replay one case
  x_fuzz file FILE                                 check one file
  x_fuzz shrink FILE [--out FILE]                  shrink a file that has a problem";

/// 单个例子最多这么久。
const LIMIT: Duration = Duration::from_secs(10);
/// 一个进程最多用这么多内存，超过就算“吃光内存”。
const MEMORY: usize = 2 << 30;
const MEMORY_EXIT: i32 = 77;
/// 和 `x` 一样大的栈。
const STACK: usize = 256 << 20;

/// 数着用了多少内存。
struct Counted;
static USED: AtomicUsize = AtomicUsize::new(0);

// SAFETY: 照原样转给系统的分配器，只多记一个数。
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if USED.fetch_add(l.size(), Ordering::Relaxed) + l.size() > MEMORY {
            std::process::exit(MEMORY_EXIT);
        }
        System.alloc(l)
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        USED.fetch_sub(l.size(), Ordering::Relaxed);
        System.dealloc(p, l)
    }
}

#[global_allocator]
static ALLOC: Counted = Counted;

fn root() -> PathBuf {
    x_sema::abs_path(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::thread::Builder::new().stack_size(STACK).spawn(move || command(&args)).ok().and_then(|t| t.join().ok()).unwrap_or(ExitCode::from(101))
}

fn command(args: &[String]) -> ExitCode {
    let mut plain = vec![];
    let mut options = BTreeMap::new();
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        match (a.strip_prefix("--"), a) {
            (Some(name), _) => drop(options.insert(name, it.next().map_or("", |s| s.as_str()))),
            (None, a) => plain.push(a.as_str()),
        }
    }
    let number = |name: &str, or: u64| options.get(name).map_or(Some(or), |s| s.parse().ok());
    let numbers: Vec<Option<u64>> = plain.iter().map(|s| s.parse().ok()).collect();
    match (args.first().map(String::as_str), plain.as_slice(), numbers.as_slice()) {
        (Some("run"), [], _) => {
            let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
            let (Some(seconds), Some(seed), Some(jobs)) = (number("seconds", 60), number("seed", 1), number("jobs", (cores / 3).clamp(1, 4) as u64)) else { return usage() };
            run(Duration::from_secs(seconds), seed, jobs.max(1))
        }
        (Some("case"), _, [Some(seed), Some(n)]) => {
            let c = gen::case(&gen::seeds(&root()), *seed, *n);
            let out = options.get("out").map_or(root().join("target/fuzz").join(file_name(&c.path)), PathBuf::from);
            let _ = std::fs::create_dir_all(out.parent().unwrap_or(Path::new(".")));
            if let Err(e) = std::fs::write(&out, &c.text) {
                eprintln!("{}: cannot write: {e}", out.display());
                return ExitCode::from(2);
            }
            println!("changed from {}, written to {}", c.path.display(), out.display());
            one(&c.path, &c.text)
        }
        (Some("file"), [file], _) => match std::fs::read_to_string(file) {
            // `--as`：当作这个路径上的文件来检查（它属于哪个包）。
            Ok(text) => one(Path::new(options.get("as").unwrap_or(file)), &text),
            Err(e) => {
                eprintln!("{file}: {e}");
                ExitCode::from(2)
            }
        },
        (Some("shrink"), [file], _) => {
            let Ok(text) = std::fs::read_to_string(file) else {
                eprintln!("{file}: cannot read");
                return ExitCode::from(2);
            };
            let at = PathBuf::from(options.get("as").unwrap_or(file));
            let Some(kind) = shrink::kind_of(&at, &text) else {
                println!("no problem in this file");
                return ExitCode::SUCCESS;
            };
            let small = shrink::shrink(&at, &text, &kind, Duration::from_secs(120));
            match options.get("out") {
                Some(out) => drop(std::fs::write(out, &small)),
                None => println!("{small}"),
            }
            eprintln!("{kind}: {} characters reduced to {}", text.chars().count(), small.chars().count());
            ExitCode::SUCCESS
        }
        (Some("worker"), _, [Some(seed), Some(from), Some(step)]) => worker(*seed, *from, *step),
        _ => usage(),
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn scratch() -> PathBuf {
    let dir = root().join(format!("target/fuzz/tmp/{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// 判定一个文件，每个问题一行：`问题<制表符>说明`。
fn one(path: &Path, text: &str) -> ExitCode {
    judge::quiet_panics();
    let dir = scratch();
    let (bad, reach) = judge::judge(path, text, &dir);
    let _ = std::fs::remove_file(dir.join("a.xs"));
    let _ = std::fs::remove_dir(&dir);
    for b in &bad {
        println!("{}\t{}", b.kind, b.detail.replace(['\n', '\t'], " "));
    }
    if bad.is_empty() {
        println!("no problem (check {}, lowering {}, {} images)", if reach.checked { "passed" } else { "reported errors" }, if reach.lowered { "passed" } else { "not finished" }, reach.images);
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// 子进程：从 `from` 起每隔 `step` 个试一个，一直试到被结束。每个例子开始前说一声，外面才知道是哪个让它死掉的。
fn worker(seed: u64, from: u64, step: u64) -> ExitCode {
    judge::quiet_panics();
    let seeds = gen::seeds(&root());
    let dir = scratch();
    let mut n = from;
    let mut out = std::io::stdout().lock();
    loop {
        if writeln!(out, "B\t{n}").and_then(|()| out.flush()).is_err() {
            return ExitCode::SUCCESS; // 外面不听了
        }
        let c = gen::case(&seeds, seed, n);
        let start = Instant::now();
        let (mut bad, reach) = judge::judge(&c.path, &c.text, &dir);
        let ms = start.elapsed().as_millis();
        if n % 50 == 0 {
            let mut r = gen::Rng::new(seed, n);
            bad.extend(judge::raw(&dir.join("raw.x"), &gen::bytes(&c.text, &mut r)));
        }
        for b in bad {
            let _ = writeln!(out, "F\t{n}\t{}\t{}", b.kind, b.detail.replace(['\n', '\t', '\r'], " "));
        }
        let _ = writeln!(out, "E\t{n}\t{}\t{}\t{}\t{ms}", u8::from(reach.checked), u8::from(reach.lowered), reach.images);
        n += step;
    }
}

struct Found {
    n: u64,
    times: u64,
    detail: String,
    size: usize,
}

#[derive(Default)]
struct Totals {
    cases: u64,
    checked: u64,
    lowered: u64,
    images: u64,
    slow: (u64, u64),
    found: BTreeMap<String, Found>,
}

enum Event {
    Line(String),
    End,
}

fn start(seed: u64, from: u64, step: u64) -> std::io::Result<(Child, std::sync::mpsc::Receiver<Event>)> {
    let mut child = Command::new(std::env::current_exe()?).args(["worker", &seed.to_string(), &from.to_string(), &step.to_string()]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let pipe = child.stdout.take().expect("just set to a pipe");
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            if tx.send(Event::Line(line)).is_err() {
                return;
            }
        }
        let _ = tx.send(Event::End);
    });
    Ok((child, rx))
}

/// 看着一个子进程，它死了、卡住了就记下来，从下一个例子重新开始。
fn watch(seed: u64, first: u64, step: u64, until: Instant, totals: &std::sync::Mutex<Totals>, seeds: &[gen::Seed]) {
    let mut from = first;
    let add = |n: u64, kind: String, detail: String| {
        let size = gen::case(seeds, seed, n).text.len();
        let mut t = totals.lock().unwrap();
        let f = t.found.entry(kind).or_insert(Found { n, times: 0, detail: detail.clone(), size });
        f.times += 1;
        if size < f.size {
            (f.n, f.detail, f.size) = (n, detail, size);
        }
    };
    while Instant::now() < until {
        let (mut child, rx) = match start(seed, from, step) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("cannot start a child process: {e}");
                return;
            }
        };
        let mut now = from;
        let mut began = Instant::now();
        loop {
            if Instant::now() >= until {
                let _ = child.kill();
                break;
            }
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(Event::Line(l)) => {
                    let f: Vec<&str> = l.split('\t').collect();
                    let n = f.get(1).and_then(|s| s.parse().ok()).unwrap_or(now);
                    match f.as_slice() {
                        ["B", ..] => (now, began) = (n, Instant::now()),
                        ["F", _, kind, detail] => add(n, kind.to_string(), detail.to_string()),
                        ["E", _, checked, lowered, images, ms] => {
                            let mut t = totals.lock().unwrap();
                            t.cases += 1;
                            t.checked += u64::from(*checked == "1");
                            t.lowered += u64::from(*lowered == "1");
                            t.images += images.parse::<u64>().unwrap_or(0);
                            t.slow = t.slow.max((ms.parse().unwrap_or(0), n));
                        }
                        _ => {}
                    }
                }
                Err(RecvTimeoutError::Timeout) if began.elapsed() > LIMIT => {
                    let _ = child.kill();
                    add(now, "hang".into(), format!("over {} seconds", LIMIT.as_secs()));
                    from = now + step;
                    break;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Event::End) | Err(RecvTimeoutError::Disconnected) => {
                    let (kind, detail) = shrink::death(child.wait().ok().and_then(|s| s.code()));
                    add(now, kind, detail);
                    from = now + step;
                    break;
                }
            }
        }
        let _ = child.wait();
    }
}

/// 每分钟写一行，中途被结束时也知道做到哪里、发现了什么。
fn progress(begin: Instant, time: Duration, totals: &std::sync::Mutex<Totals>) {
    let mut told = std::collections::BTreeSet::new();
    let mut next = Duration::from_secs(60);
    while next < time {
        std::thread::sleep(next.saturating_sub(begin.elapsed()));
        let t = totals.lock().unwrap();
        println!("{} s: {} cases, {} images, {} kinds of problems", next.as_secs(), t.cases, t.images, t.found.len());
        for (kind, f) in &t.found {
            if told.insert(kind.clone()) {
                println!("   {kind}  replay: case SEED {}", f.n);
            }
        }
        next += Duration::from_secs(60);
    }
}

fn run(time: Duration, seed: u64, jobs: u64) -> ExitCode {
    let seeds = gen::seeds(&root());
    let begin = Instant::now();
    let totals = std::sync::Mutex::new(Totals::default());
    println!("{} seed files, {jobs} processes, {} seconds, random seed {seed}", seeds.len(), time.as_secs());
    std::thread::scope(|s| {
        for j in 0..jobs {
            let (totals, seeds) = (&totals, &seeds);
            s.spawn(move || watch(seed, j, jobs, begin + time, totals, seeds));
        }
        s.spawn(|| progress(begin, time, &totals));
    });
    let t = totals.into_inner().unwrap();
    println!("tried {} cases: {} passed the check, {} passed lowering, {} images built; slowest {} ms (number {})", t.cases, t.checked, t.lowered, t.images, t.slow.0, t.slow.1);
    let _ = std::fs::remove_dir_all(root().join("target/fuzz/tmp"));
    if t.found.is_empty() {
        println!("no problems found");
        return ExitCode::SUCCESS;
    }
    let dir = root().join("target/fuzz/found");
    let _ = std::fs::create_dir_all(&dir);
    println!("found {} kinds of problems, shrinking...", t.found.len());
    let next = std::sync::Mutex::new(t.found.iter().enumerate());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| loop {
                let Some((i, (kind, f))) = next.lock().unwrap().next() else { return };
                let c = gen::case(&seeds, seed, f.n);
                let small = shrink::shrink(&c.path, &c.text, kind, Duration::from_secs(90));
                let file = dir.join(format!("{seed}_{}_{}", f.n, file_name(&c.path)));
                let _ = std::fs::write(&file, &small);
                let shown: String = small.chars().take(400).collect();
                println!("\n{}. {kind} ({} times)\n   {}\n   replay: case {seed} {}  original file: {}\n   shrunk: {}\n{}", i + 1, f.times, f.detail, f.n, c.path.display(), file.display(), shown.trim_end());
            });
        }
    });
    ExitCode::FAILURE
}
