//! Put a finished program in its fixed place, open it and hear back from it.
//! X decides when. Paths, ownership and the start command are settled here, and
//! a new version that does not open leaves the previous file as it was.
use crate::{
    desktop::{hidden, instance},
    place::{self, Place},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    env, fs, io,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

type Result<T> = std::result::Result<T, String>;
pub const TAKE_OVER: &str = "--take-over";
const OPENED: &str = "ready";

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Place,
    Launch,
    Undo,
    /// Start the delivered program again, as if from its icon.
    Open,
    /// Show where delivered programs are kept.
    Reveal,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Order {
    action: Action,
    app: String,
    /// Relative to the desk, exactly where X exported this version.
    file: String,
    /// Replace the program this window runs from, not the one on the shelf.
    here: bool,
    limit_ms: u64,
}

/// What it takes to put the previous version back.
struct Placed {
    app: String,
    source: PathBuf,
    target: PathBuf,
    old: Option<PathBuf>,
    here: bool,
}

type Outcome = (Result<String>, Option<Placed>);

#[derive(Default)]
pub struct Handoff {
    placed: Option<Placed>,
    work: Option<(mpsc::Receiver<Outcome>, JoinHandle<()>, Option<Action>)>,
    opened: bool,
}

impl Handoff {
    pub fn begin(&mut self, target: Value) {
        self.opened = false;
        let (tx, rx) = mpsc::channel();
        let placed = self.placed.take();
        let order = serde_json::from_value::<Order>(target);
        let action = order.as_ref().ok().map(|order| order.action);
        let worker = thread::spawn(move || {
            let _ = tx.send(match order {
                Ok(order) => run(place::here(), &order, placed),
                Err(_) => (Err(x_ide_text::t!("交付参数无效。").into()), placed),
            });
        });
        self.work = Some((rx, worker, action));
    }

    pub fn poll(&mut self) -> Option<Value> {
        let (rx, _, action) = self.work.as_ref()?;
        let launching = *action == Some(Action::Launch);
        let (result, placed) = match rx.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return None,
            Err(_) => (Err(x_ide_text::t!("交付中断，请核对软件文件。").into()), None),
        };
        self.work = None;
        self.placed = placed;
        self.opened = launching && result.is_ok();
        Some(match result {
            Ok(body) => json!({"body":body}),
            Err(error) => json!({"error":error}),
        })
    }

    /// A program is being put in place or started. Showing one that is already
    /// there changes nothing and may be interrupted.
    pub fn delivering(&self) -> bool {
        matches!(&self.work, Some((_, _, action))
            if !matches!(action, Some(Action::Open | Action::Reveal)))
    }

    /// Only the reply right after a confirmed launch may close this window.
    pub fn take_opened(&mut self) -> bool {
        std::mem::take(&mut self.opened)
    }

    /// The new version is on screen, so its file stays.
    pub fn keep(&mut self) {
        self.placed = None;
    }

    /// Stopping between the steps leaves the previous version in its place.
    pub fn cancel(&mut self) -> Result<()> {
        match self.placed.take() {
            Some(done) => {
                restore(&done).map_err(|e| x_ide_text::t!("换不回 {1}：{2}", done.target.display(), e))
            }
            None => Ok(()),
        }
    }

    /// A closing window still waits, so that a failed start restores the file.
    pub fn finish(&mut self) {
        if let Some((rx, worker, _)) = self.work.take() {
            let _ = worker.join();
            self.placed = rx.try_recv().ok().and_then(|(_, placed)| placed);
        }
        let _ = self.cancel();
    }
}

fn run(place: &Place, order: &Order, placed: Option<Placed>) -> Outcome {
    match (order.action, placed) {
        (Action::Place, _) => match put(place, order) {
            Ok(done) => (Ok(done.target.display().to_string()), Some(done)),
            Err(why) => (Err(why), None),
        },
        (Action::Launch, Some(done)) if !done.here && done.app == order.app => (
            open(
                place,
                &done,
                Duration::from_millis(order.limit_ms.clamp(1, 180_000)),
            )
            .map(|()| done.target.display().to_string()),
            None,
        ),
        (Action::Undo, Some(done)) if done.app == order.app => (
            restore(&done)
                .map(|()| done.source.display().to_string())
                .map_err(|e| x_ide_text::t!("换不回 {1}：{2}", done.target.display(), e)),
            None,
        ),
        (Action::Open, placed) => (reopen(place, &order.app), placed),
        (Action::Reveal, placed) => (reveal(place, &order.app), placed),
        (_, placed) => (Err(x_ide_text::t!("没有与此请求对应的成品。").into()), placed),
    }
}

/// The exact export of this project on this desk, not a path from a page.
fn product(place: &Place, order: &Order) -> Result<PathBuf> {
    let wrong: &str = x_ide_text::t!("成品与当前项目不符。");
    let parts: Vec<_> = Path::new(&order.file)
        .components()
        .map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect::<Option<_>>()
        .ok_or(wrong)?;
    let ["exports", app, edition, name] = parts[..] else {
        return Err(wrong.into());
    };
    if app != order.app
        || !place::label(app)
        || edition.parse::<u64>().map_or(true, |n| n == 0)
        || !name.to_lowercase().ends_with(".exe")
    {
        return Err(wrong.into());
    }
    let desk = place.desk.canonicalize().map_err(|e| e.to_string())?;
    let file = place.desk.join(&order.file);
    if file
        .canonicalize()
        .map_err(|e| x_ide_text::t!("找不到成品：{1}", e))?
        != desk.join("exports").join(app).join(edition).join(name)
        || !file.is_file()
        || !ours(&file, app, &place.desk)
    {
        return Err(wrong.into());
    }
    Ok(file)
}

fn ours(exe: &Path, app: &str, desk: &Path) -> bool {
    place::identity(exe)
        .is_some_and(|i| i.app == app && i.origin.is_some() && i.origin == place::origin(desk))
}

fn put(place: &Place, order: &Order) -> Result<Placed> {
    let source = product(place, order)?;
    let target = if order.here {
        let exe = env::current_exe().map_err(|e| e.to_string())?;
        if place.app.as_ref() != Some(&order.app) || !crate::package::embedded(&exe) {
            return Err(x_ide_text::t!("这个窗口运行的不是该软件，不能原地换新。").into());
        }
        exe
    } else {
        let shelf = place.shelf();
        fs::create_dir_all(&shelf).map_err(|e| x_ide_text::t!("建不了 {1}：{2}", shelf.display(), e))?;
        let target = shelf.join(source.file_name().unwrap());
        if target.exists() && !ours(&target, &order.app, &place.desk) {
            return Err(x_ide_text::t!("{1} 已经是另一个软件。请在 ui/app.json 里换一个 title，重新试运行后再交付。", target.display()));
        }
        target
    };
    let failed = |e: io::Error| x_ide_text::t!("写不了 {1}：{2}", target.display(), e);
    let old = if target.exists() {
        let aside = (1..1000)
            .map(|n| target.with_extension(format!("{n}.old")))
            .find(|p| !p.exists())
            .ok_or(x_ide_text::t!("换下来的旧文件太多，请先清理软件所在的文件夹。"))?;
        // A running program cannot be overwritten, but it can be renamed.
        fs::rename(&target, &aside).map_err(failed)?;
        Some(aside)
    } else {
        None
    };
    if let Err(e) = bring(&source, &target) {
        if let Some(old) = &old {
            fs::rename(old, &target).map_err(|back| {
                x_ide_text::t!("写不了 {1}：{2}。旧软件暂时叫 {3}，也没能改回来：{4}", target.display(), e, old.display(), back)
            })?;
        }
        return Err(failed(e));
    }
    Ok(Placed {
        app: order.app.clone(),
        source,
        target,
        old,
        here: order.here,
    })
}

/// The program may have been moved to another drive. Publish by name only.
fn bring(from: &Path, to: &Path) -> io::Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let near = to.with_extension("partial");
    let copied = fs::copy(from, &near)
        .and_then(|_| fs::File::options().write(true).open(&near)?.sync_all())
        .and_then(|()| fs::rename(&near, to));
    if copied.is_err() {
        let _ = fs::remove_file(&near);
        return copied;
    }
    let _ = fs::remove_file(from);
    Ok(())
}

fn restore(done: &Placed) -> io::Result<()> {
    // Scanners and a program that just ended can hold the file for a moment.
    let retry = |from: &Path, to: &Path| {
        let mut last = Ok(());
        for _ in 0..25 {
            last = bring(from, to);
            if last.is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
        last
    };
    retry(&done.target, &done.source)?;
    match &done.old {
        Some(old) => retry(old, &done.target),
        None => Ok(()),
    }
}

fn open(place: &Place, done: &Placed, limit: Duration) -> Result<()> {
    let key = instance::key(&place.desk, &done.app);
    let running = || key.as_deref().is_some_and(instance::is_open);
    let was_open = running();
    let Err(why) = start(&done.target, limit) else {
        if let Some(old) = &done.old {
            let _ = fs::remove_file(old);
        }
        retire(place, done);
        return Ok(());
    };
    let back = restore(done);
    if back.is_ok() && was_open && !running() {
        // It closed to make room for a version that never opened.
        let _ = command(&done.target).stdout(Stdio::null()).spawn();
    }
    match back {
        Ok(()) => Err(why),
        Err(e) => Err(x_ide_text::t!("{1}\n也没能换回原来的文件：{2}", why, e)),
    }
}

fn command(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(exe.parent().unwrap_or(Path::new(".")))
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

fn start(exe: &Path, limit: Duration) -> Result<()> {
    let mut child = command(exe)
        .arg(TAKE_OVER)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| x_ide_text::t!("打不开 {1}：{2}", exe.display(), e))?;
    // This window is in front now. Let the new one take that place.
    // SAFETY: only passes the id of the child started above.
    unsafe { AllowSetForegroundWindow(child.id()) };
    let output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let _ = io::Read::take(BufReader::new(output), 16 * 1024).read_line(&mut line);
        let _ = tx.send(line);
    });
    let why = match rx.recv_timeout(limit) {
        Ok(line) if line.trim() == OPENED => return Ok(()),
        Ok(line) if line.trim().is_empty() => x_ide_text::t!("程序自己退出了，没有说明原因。").into(),
        Ok(line) => line.trim().to_owned(),
        Err(RecvTimeoutError::Timeout) => {
            x_ide_text::t!("等了 {1} 秒还没有打开。", limit.as_secs())
        }
        Err(_) => x_ide_text::t!("没有收到它的回报。").into(),
    };
    let _ = child.kill();
    let _ = child.wait();
    Err(why)
}

/// Programs on the shelf that were made from this project on this desk.
fn shelved<'a>(place: &'a Place, app: &'a str) -> impl Iterator<Item = PathBuf> + 'a {
    fs::read_dir(place.shelf())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(move |p| {
            p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                && ours(p, app, &place.desk)
        })
}

/// A program that is open already comes to the front instead of starting twice.
fn reopen(place: &Place, app: &str) -> Result<String> {
    let exe = shelved(place, app)
        .next()
        .ok_or(x_ide_text::t!("还没有交付过这个应用，或者软件已经被移走。"))?;
    let child = command(&exe)
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| x_ide_text::t!("打不开 {1}：{2}", exe.display(), e))?;
    // SAFETY: only passes the id of the child started above.
    unsafe { AllowSetForegroundWindow(child.id()) };
    Ok(exe.display().to_string())
}

fn reveal(place: &Place, app: &str) -> Result<String> {
    let shelf = place.shelf();
    if !shelf.is_dir() {
        return Err(x_ide_text::t!("还没有交付过软件。").into());
    }
    let shown = shelved(place, app).next();
    let mut cmd = Command::new(
        PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
            .join("explorer.exe"),
    );
    // Explorer splits its command line itself. A file name cannot hold a quote.
    match &shown {
        Some(exe) => cmd.raw_arg(format!("/select,\"{}\"", exe.display())),
        None => cmd.raw_arg(format!("\"{}\"", shelf.display())),
    };
    if !hidden() {
        cmd.spawn()
            .map_err(|e| x_ide_text::t!("打不开 {1}：{2}", shelf.display(), e))?;
    }
    Ok(shown.unwrap_or(shelf).display().to_string())
}

/// After a change of title the same program would stay twice on the shelf.
fn retire(place: &Place, done: &Placed) {
    let shelf = place.shelf();
    let names: Vec<_> = shelved(place, &done.app)
        .filter(|p| p != &done.target)
        .filter_map(|p| p.file_name()?.to_str().map(str::to_owned))
        .collect();
    if names.is_empty() {
        return;
    }
    if let Ok(folder) = x_files::Folder::open(&shelf, true) {
        for name in names {
            let _ = folder.perform(x_files::Request::Remove(name), &[]);
        }
    }
}

/// Remove files a previous update of this program moved aside.
pub fn clean(place: &Place) {
    let (Ok(exe), Some(app)) = (env::current_exe(), &place.app) else {
        return;
    };
    let (Some(dir), Some(stem)) = (exe.parent(), exe.file_stem().and_then(|s| s.to_str())) else {
        return;
    };
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let aside = name
            .to_str()
            .and_then(|n| {
                n.strip_prefix(stem)?
                    .strip_prefix('.')?
                    .strip_suffix(".old")
            })
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()));
        if aside && place::identity(&entry.path()).is_some_and(|i| &i.app == app) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

static AWAITED: AtomicBool = AtomicBool::new(false);

/// The window that started this program is waiting for a single line.
pub fn await_report() {
    AWAITED.store(true, Ordering::Release);
}

/// Say once whether this program opened. Later events are its own business.
pub fn report(result: std::result::Result<(), &str>) {
    if !AWAITED.swap(false, Ordering::AcqRel) {
        return;
    }
    let line = match result {
        Ok(()) => OPENED.to_owned(),
        Err(why) => why.split_whitespace().collect::<Vec<_>>().join(" "),
    };
    let mut out = io::stdout();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}
