//! 启动 `x` 检查、测试、编译（project.md 第 4、5 节）。
use super::*;
use crate::os;
use serde_json::{Map, Value};
use std::{
    collections::VecDeque,
    ffi::OsStr,
    fs,
    io::{self, BufRead, BufReader, ErrorKind, Read},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError},
        Mutex,
    },
    thread,
    time::Instant,
};
use x_pack::Source;

const MAX_PROBLEMS: usize = 500;
const MAX_FAILURES: usize = 100;
/// 一段说明最多这么多字节，免得测试打印的日志把线的内存占满。
const MAX_TEXT: usize = 64 << 10;
/// `x` 运行时需要的环境变量，别的都不给：测试运行的是模型写的代码。`x` 用 PATH 找 git。
const KEPT: [&str; 2] = ["PATH", "SYSTEMROOT"];

/// 取消和超时都落到这里：结束 `x` 和它启动的全部进程。
#[derive(Default)]
pub(crate) struct Stop(Mutex<State>);
#[derive(Default)]
struct State {
    stopped: bool,
    tree: Option<os::Tree>,
}
impl Stop {
    pub(crate) fn now(&self) {
        let mut state = self.0.lock().unwrap();
        state.stopped = true;
        if let Some(tree) = &state.tree {
            tree.kill();
        }
    }
    /// 已经取消时不启动，返回空。
    fn start(&self, cmd: &mut Command) -> io::Result<Option<Child>> {
        let mut state = self.0.lock().unwrap();
        if state.stopped {
            return Ok(None);
        }
        os::Tree::prepare(cmd);
        let mut child = cmd.spawn()?;
        match os::Tree::adopt(&child) {
            Ok(tree) => state.tree = Some(tree),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        }
        Ok(Some(child))
    }
    /// 结束了没有。结束时把它留下的子进程也收拾掉。
    fn settle(&self, child: &mut Child) -> io::Result<Option<ExitStatus>> {
        let mut state = self.0.lock().unwrap();
        let Some(tree) = &state.tree else {
            return child.try_wait();
        };
        let status = tree.settle(child)?;
        if status.is_some() {
            state.tree = None;
        }
        Ok(status)
    }
}

/// `x` 的输出变成的结果。
#[derive(Default)]
struct Report {
    errors: Vec<Problem>,
    warnings: Vec<Problem>,
    passed: u64,
    failures: Vec<Failed>,
    images: Vec<String>,
    /// 后端编译失败。
    broken: Option<String>,
}

impl Report {
    fn problems(&mut self) -> Vec<Problem> {
        let mut all = std::mem::take(&mut self.errors);
        all.append(&mut self.warnings);
        all.truncate(MAX_PROBLEMS);
        all
    }
    /// 不认识的行跳过。
    fn line(&mut self, line: &[u8]) {
        let Ok(Value::Object(o)) = serde_json::from_slice(line) else {
            return;
        };
        let failure = |name: &str, file: &str, line| Failed {
            name: name.into(),
            file: text(&o, file),
            line,
            text: text(&o, "text"),
        };
        if o.contains_key("code") {
            let fix = o.get("fix").and_then(Value::as_object).map(|f| Fix {
                line: number(f, "line"),
                col: number(f, "col"),
                len: number(f, "len"),
                replace: text(f, "replace"),
            });
            let warning = o.get("severity").is_some_and(|s| s == "warning");
            let list = if warning {
                &mut self.warnings
            } else {
                &mut self.errors
            };
            if list.len() < MAX_PROBLEMS {
                list.push(Problem {
                    file: text(&o, "file"),
                    line: number(&o, "line"),
                    col: number(&o, "col"),
                    code: text(&o, "code"),
                    warning,
                    message: text(&o, "message"),
                    hint: o.get("hint").and_then(Value::as_str).map(clip),
                    fix,
                });
            }
        } else if o.contains_key("test") {
            if o.get("status").is_some_and(|s| s == "pass") {
                self.passed += 1;
            } else if self.failures.len() < MAX_FAILURES {
                let name = text(&o, "test");
                self.failures
                    .push(failure(&name, "file", number(&o, "line")));
            }
        } else if o.contains_key("snapshot") {
            if self.failures.len() < MAX_FAILURES {
                self.failures.push(failure("工具说明", "snapshot", 1));
            }
        } else if o.contains_key("image") {
            self.images.push(text(&o, "image"));
        } else if o.contains_key("failed") {
            self.broken.get_or_insert_with(|| text(&o, "message"));
        }
    }
}

fn text(o: &Map<String, Value>, key: &str) -> String {
    o.get(key)
        .and_then(Value::as_str)
        .map(clip)
        .unwrap_or_default()
}
fn number(o: &Map<String, Value>, key: &str) -> u32 {
    let n = o.get(key).and_then(Value::as_u64);
    n.and_then(|n| n.try_into().ok()).unwrap_or_default()
}
fn clip(s: &str) -> String {
    if s.len() <= MAX_TEXT {
        return s.into();
    }
    format!("{}…", &s[..s.floor_char_boundary(MAX_TEXT)])
}

/// 一次运行用的临时目录。`x` 被强行结束时来不及自己清理。
struct Temp(PathBuf);
impl Temp {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("x-project-{}-{id}", std::process::id()));
        fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 编译用的新目录。没有做成就删掉。
struct Fresh {
    path: PathBuf,
    name: String,
    keep: bool,
}
impl Fresh {
    fn new(parent: &Path) -> io::Result<Self> {
        let number =
            |e: io::Result<fs::DirEntry>| e.ok()?.file_name().to_str()?.parse::<u64>().ok();
        let mut n = fs::read_dir(parent)?.filter_map(number).max().unwrap_or(0);
        loop {
            n += 1;
            let path = parent.join(n.to_string());
            match fs::create_dir(&path) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
                Ok(()) => {
                    return Ok(Self {
                        path,
                        name: n.to_string(),
                        keep: false,
                    })
                }
            }
        }
    }
}
impl Drop for Fresh {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

impl Opened {
    pub(super) fn check(&self, stop: &Arc<Stop>) -> Result<Answer, Failure> {
        let mut r = self.run(&["check", ".", "--json"].map(OsStr::new), self.check, stop)?;
        Ok(Answer::Check(r.problems()))
    }

    pub(super) fn test(&self, stop: &Arc<Stop>) -> Result<Answer, Failure> {
        let mut r = self.run(&["test", ".", "--json"].map(OsStr::new), self.run, stop)?;
        Ok(Answer::Test {
            problems: r.problems(),
            passed: r.passed,
            failures: r.failures,
        })
    }

    pub(super) fn build(&self, stop: &Arc<Stop>) -> Result<Answer, Failure> {
        let mut dir = Fresh::new(&self.images)
            .map_err(|e| Failure::Failed(format!("无法创建放镜像的目录：{e}")))?;
        let out = plain(&dir.path);
        let mut args = ["build", ".", "--offline", "--json", "--out"]
            .map(OsStr::new)
            .to_vec();
        args.push(out.as_os_str());
        let mut r = self.run(&args, self.run, stop)?;
        if !r.errors.is_empty() {
            r.images.clear();
        }
        dir.keep = !r.images.is_empty();
        r.images.sort();
        let place = |name: String| {
            let path = format!("{}/{name}.xs", dir.name);
            (name, path)
        };
        Ok(Answer::Build {
            problems: r.problems(),
            images: r.images.drain(..).map(place).collect(),
        })
    }

    fn run(&self, args: &[&OsStr], limit: Duration, stop: &Arc<Stop>) -> Result<Report, Failure> {
        let failed = |what: &str, e: io::Error| Failure::Failed(format!("{what}：{e}"));
        if !self.root.join("x.pack").is_file() {
            return Err(Failure::Failed("项目目录里没有 x.pack".into()));
        }
        if let Some(path) = self.outside(&self.root, &mut vec![]) {
            return Err(Failure::Denied(path));
        }
        let end = Instant::now() + limit;
        let temp = Temp::new().map_err(|e| failed("无法创建临时目录", e))?;
        let mut cmd = Command::new(plain(&self.tool));
        cmd.args(args)
            .current_dir(plain(&self.root))
            .env_clear()
            .envs(KEPT.iter().filter_map(|k| Some((k, std::env::var_os(k)?))))
            .envs(["TMPDIR", "TEMP", "TMP"].map(|k| (k, &temp.0)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let cancelled = || Failure::Failed("已取消".into());
        let mut child = stop
            .start(&mut cmd)
            .map_err(|e| failed("无法启动 x", e))?
            .ok_or_else(cancelled)?;
        let lines = stream(child.stdout.take().unwrap());
        let notes = tail(child.stderr.take().unwrap());
        let mut report = Report::default();
        let mut open = true;
        let mut status = None;
        while Instant::now() < end && (open || status.is_none()) {
            let wait = Duration::from_millis(10);
            match lines.recv_timeout(wait) {
                Ok(line) => {
                    report.line(&line);
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) if open => open = false,
                Err(RecvTimeoutError::Disconnected) => thread::sleep(wait),
            }
            // `x` 结束以后，它留下的进程也要结束，不然它们可能一直占着输出。
            if status.is_none() {
                status = stop
                    .settle(&mut child)
                    .map_err(|e| failed("等待 x 失败", e))?;
            }
        }
        let status = status.filter(|_| !open);
        let Some(status) = status else {
            stop.now();
            // 确实结束了才让出项目，免得和下一件事同时动文件。
            while matches!(stop.settle(&mut child), Ok(None)) {
                thread::sleep(Duration::from_millis(5));
            }
            return Err(Failure::Timeout);
        };
        if stop.0.lock().unwrap().stopped {
            return Err(cancelled());
        }
        if let Some(why) = report.broken {
            return Err(Failure::Failed(self.scrub(&why)));
        }
        if !status.success() && report.errors.is_empty() && report.failures.is_empty() {
            let notes = notes
                .recv_timeout(Duration::from_secs(1))
                .unwrap_or_default();
            let notes = Vec::from(notes).join("\n");
            let why = if notes.is_empty() {
                format!("x 没有说明原因（{status}）")
            } else {
                self.scrub(&notes)
            };
            return Err(Failure::Failed(why));
        }
        Ok(report)
    }

    /// 本地依赖指到了项目外面时，返回 `x.pack` 里写的那个路径。清单写错的由 `x` 报告。
    fn outside(&self, dir: &Path, seen: &mut Vec<PathBuf>) -> Option<String> {
        seen.push(dir.into());
        let text = fs::read_to_string(dir.join("x.pack")).ok()?;
        for dep in x_pack::parse(&text).0?.deps {
            let Source::Path(path) = dep.source else {
                continue;
            };
            let Ok(target) = dir.join(&path).canonicalize() else {
                // 不存在的路径按字面算，`..` 太多就是出去了。
                if climbs(dir.strip_prefix(&self.root).ok()?, &path) {
                    return Some(path);
                }
                continue;
            };
            if !target.starts_with(&self.root) {
                return Some(path);
            }
            if !seen.contains(&target) {
                if let Some(path) = self.outside(&target, seen) {
                    return Some(path);
                }
            }
        }
        None
    }

    /// 去掉文字里项目所在的位置，线只应当看到相对路径。
    fn scrub(&self, text: &str) -> String {
        let verbatim = self.root.to_string_lossy().into_owned();
        let root = plain(&self.root).to_string_lossy().into_owned();
        let mut text = text.to_owned();
        for root in [&verbatim, &root, &root.replace('\\', "/")] {
            for end in ["\\", "/", ""] {
                text = text.replace(
                    &format!("{root}{end}"),
                    if end.is_empty() { "." } else { "" },
                );
            }
        }
        clip(&text)
    }
}

/// 从项目里的 `at` 出发，按字面走 `path` 会不会越过项目目录。
fn climbs(at: &Path, path: &str) -> bool {
    use std::path::Component::*;
    let mut depth = at.components().count();
    for part in Path::new(path).components() {
        match part {
            CurDir => {}
            Normal(_) => depth += 1,
            ParentDir if depth > 0 => depth -= 1,
            _ => return true,
        }
    }
    false
}

/// 逐行交过来。对方不收时停下。
fn stream(from: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (send, lines) = mpsc::sync_channel(64);
    thread::spawn(move || {
        let mut from = BufReader::new(from);
        loop {
            let mut line = vec![];
            match from.read_until(b'\n', &mut line) {
                Ok(n) if n > 0 && send.send(line).is_ok() => {}
                _ => break,
            }
        }
    });
    lines
}

/// 读到结束，只交回最后几行。
fn tail(from: impl Read + Send + 'static) -> mpsc::Receiver<VecDeque<String>> {
    let (send, done) = mpsc::sync_channel(1);
    let lines = stream(from);
    thread::spawn(move || {
        let mut last = VecDeque::new();
        for line in lines {
            let line = String::from_utf8_lossy(&line).trim_end().to_owned();
            if !line.is_empty() {
                last.push_back(line);
            }
            if last.len() > 5 {
                last.pop_front();
            }
        }
        let _ = send.send(last);
    });
    done
}
