//! Optional native desktop. The trusted host selects an absolute provider path.
//! No windowing library is loaded by command-line or server applications.
use super::endpoint::{closed, denied};
use super::*;
mod web;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::atomic::{AtomicI64, Ordering},
    time::Instant,
};
pub use web::Browser;
#[derive(Debug)]
pub(super) struct PlatformError(pub(super) &'static str);
impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for PlatformError {}
const OPS: [&str; 5] = [
    "gui.open",
    "gui.next",
    "gui.present",
    "gui.perform",
    "gui.close",
];
pub struct Desktop {
    pub provider: PathBuf,
    pub hidden: bool,
    pub clipboard: bool,
    pub dialogs: bool,
    /// Optional host-owned tray entry and notification, never populated by X.
    pub tray: bool,
    pub notification: Option<String>,
}
pub(in crate::runtime::v5::allowed) struct Gui {
    browser: Option<Browser>,
    policy: Desktop,
    owner: OnceLock<StrandId>,
    session: Mutex<Option<Session>>,
    receiver: Arc<Semaphore>,
    received: Arc<std::sync::atomic::AtomicBool>,
}
impl Runtime {
    pub fn allow_gui(
        &self,
        strand: &str,
        key: &str,
        policy: Desktop,
        wait: Duration,
    ) -> Result<(), String> {
        self.desktop_site(strand, key, policy, None, wait)
    }
    fn desktop_site(
        &self,
        strand: &str,
        key: &str,
        policy: Desktop,
        browser: Option<Browser>,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant the desktop".into());
        }
        if policy.hidden && (policy.tray || policy.notification.is_some())
            || policy
                .notification
                .as_ref()
                .is_some_and(|v| v.len() > 256 || v.contains('\0'))
        {
            return Err("invalid desktop notification configuration".into());
        }
        #[cfg(windows)]
        if policy.notification.is_some() && !policy.tray {
            return Err("Windows notifications need permission for the system tray".into());
        }
        if !policy.provider.is_absolute() || !policy.provider.is_file() {
            return Err("expected the absolute path of a trusted desktop provider".into());
        }
        #[cfg(windows)]
        if !policy
            .provider
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("exe"))
        {
            return Err("the desktop provider must be an exe".into());
        }
        let kind = if browser.is_some() {
            What::Browser
        } else {
            What::Gui
        };
        self.install_allowed(
            strand,
            key,
            kind(Arc::new(Gui {
                browser,
                policy,
                owner: OnceLock::new(),
                session: Mutex::new(None),
                receiver: Arc::new(Semaphore::new(1)),
                received: Arc::default(),
            })),
            false,
            wait,
        )
    }
}
struct Session {
    pages: web::Pages,
    child: Arc<Mutex<Child>>,
    input: Arc<Mutex<Option<ChildStdin>>>,
    output: BufReader<ChildStdout>,
    windows: BTreeMap<i64, Window>,
    pending: Option<Vec<u8>>,
    deadline: Arc<Mutex<Option<Instant>>>,
}
struct Window {
    revision: i64,
    sequence: u64,
    closing: bool,
}
fn text(input: &mut Input<'_>, cap: usize) -> ResultIo<String> {
    let s = input.string().ok_or_else(bad)?;
    if s.len() > cap || s.contains('\0') {
        return Err(bad());
    }
    Ok(s)
}
fn int(input: &mut Input<'_>) -> ResultIo<i64> {
    input.i64().ok_or_else(bad)
}
fn coord(input: &mut Input<'_>) -> ResultIo<i64> {
    let n = int(input)?;
    if !(0..=32767).contains(&n) {
        return Err(bad());
    }
    Ok(n)
}
fn count(input: &mut Input<'_>, limit: usize) -> ResultIo<usize> {
    input.count().filter(|n| *n <= limit).ok_or_else(bad)
}
fn frame(input: &mut Input<'_>) -> ResultIo<(i64, i64, Value)> {
    let mut f = section(input)?;
    let id = int(&mut f)?;
    let rev = int(&mut f)?;
    let theme = case(&mut f)?.0;
    let focus = int(&mut f)?;
    let mut controls = vec![];
    let mut ids = std::collections::BTreeSet::new();
    for _ in 0..count(&mut f, 128)? {
        let mut c = section(&mut f)?;
        let key = int(&mut c)?;
        if key <= 0 || !ids.insert(key) {
            return Err(bad());
        }
        let name = text(&mut c, 1024)?;
        let mut r = section(&mut c)?;
        let rect = [
            coord(&mut r)?,
            coord(&mut r)?,
            coord(&mut r)?,
            coord(&mut r)?,
        ];
        let (role, mut b) = case(&mut c)?;
        let enabled = byte(&mut c)? != 0;
        let mut first = 0;
        let data = match role {
            0 => {
                let mut items = vec![];
                for _ in 0..count(&mut b, 32)? {
                    items.push(case(&mut b)?.0)
                }
                json!(items)
            }
            1 => json!(case(&mut b)?.0),
            2 => {
                let value = text(&mut b, 65536)?;
                let mut sel = section(&mut b)?;
                let a = number(&mut sel)?;
                let z = number(&mut sel)?;
                if a.max(z) > value.chars().count() as u64 {
                    return Err(bad());
                }
                let ime = text(&mut b, 65536)?;
                json!([value, a, z, ime])
            }
            3 => {
                let mut lines = vec![];
                for _ in 0..count(&mut b, 65537)? {
                    lines.push(text(&mut b, 65536)?)
                }
                first = number(&mut b)? as usize;
                json!(lines.get(first..).ok_or_else(bad)?.join("\n"))
            }
            4 => json!(text(&mut b, 65536)?),
            _ => return Err(bad()),
        };
        controls.push(
            json!({"key":key,"name":name,"rect":rect,"role":role,"enabled":enabled,"data":data,"first":first}),
        );
    }
    if focus != 0 && !ids.contains(&focus) {
        return Err(bad());
    }
    Ok((
        id,
        rev,
        json!({"op":"present","id":id,"rev":rev,"theme":theme,"focus":focus,"controls":controls}),
    ))
}
fn event(v: &Value) -> ResultIo<Vec<u8>> {
    let mut o = Output::default();
    let n = |k: &str| {
        v[k].as_u64()
            .filter(|x| *x <= i64::MAX as u64)
            .ok_or_else(bad)
    };
    let s = || {
        v["text"]
            .as_str()
            .filter(|s| s.len() <= 65536)
            .ok_or_else(bad)
    };
    let flag = || v["flag"].as_bool().map(u8::from).ok_or_else(bad);
    let kind = v["kind"].as_str().ok_or_else(bad)?;
    let mut input = Output::default();
    match kind {
        "resize" => {
            let size = [n("w")?, n("h")?, n("scale")?];
            input.u32(0).record(|o| {
                o.record(|o| {
                    for x in size {
                        o.i64(x);
                    }
                })
            });
        }
        "focus" => {
            let f = flag()?;
            input.u32(1).record(|o| o.0.push(f))
        }
        "key" => {
            let name = s()?;
            input.u32(2).record(|o| {
                o.string(name);
                o.0.extend([1, 0]);
            })
        }
        "compose" | "commit" => {
            let value = s()?;
            input
                .u32(if kind == "compose" { 4 } else { 5 })
                .record(|o| {
                    o.string(value);
                })
        }
        "request" => system::choice(&mut input, 6),
        "closed" => system::choice(&mut input, 7),
        "select" => {
            let a = n("a")?;
            let b = n("b")?;
            o.u32(1).record(|o| {
                o.record(|o| {
                    o.i64(a).i64(b);
                })
            });
        }
        "invoke" => {
            let cmd = n("cmd")?;
            if cmd > 4 {
                return Err(bad());
            }
            o.u32(2).record(|o| system::choice(o, cmd as u32))
        }
        "scroll" => {
            let first = n("first")?;
            o.u32(3).record(|o| {
                o.i64(first);
            })
        }
        "pasted" => {
            let value = s()?;
            o.u32(4).record(|o| {
                o.string(value);
            })
        }
        "answer" => {
            let f = flag()?;
            o.u32(5).record(|o| o.0.push(f))
        }
        _ => return Err(bad()),
    }
    if !input.0.is_empty() {
        o.u32(0).record(|o| o.0.extend(input.0))
    }
    Ok(o.0)
}
impl Drop for Session {
    fn drop(&mut self) {
        let mut c = self.child.lock().unwrap();
        let _ = c.kill();
        let _ = c.wait();
    }
}
impl Session {
    fn spawn(policy: &Desktop, site: &Site, browser: Option<&Browser>) -> ResultIo<Self> {
        let hold = site
            .gate
            .enter(false, Arc::new(Stop::default()), None)
            .ok_or_else(closed)?;
        let mut cmd = Command::new(&policy.provider);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env_clear();
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
            for k in [
                "SystemRoot",
                "SystemDrive",
                "ProgramData",
                "WINDIR",
                "TEMP",
                "TMP",
                "USERPROFILE",
                "LOCALAPPDATA",
                "APPDATA",
            ] {
                if let Some(v) = std::env::var_os(k) {
                    cmd.env(k, v);
                }
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            for k in [
                "HOME",
                "USER",
                "LANG",
                "LC_ALL",
                "XAUTHORITY",
                "XDG_RUNTIME_DIR",
                "DBUS_SESSION_BUS_ADDRESS",
                "GTK_IM_MODULE",
                "XMODIFIERS",
                "GDK_BACKEND",
                "AT_SPI_BUS_ADDRESS",
            ] {
                if let Some(v) = std::env::var_os(k) {
                    cmd.env(k, v);
                }
            }
            if let Ok(d) = std::env::var("DISPLAY") {
                if d.starts_with(':') && d[1..].bytes().all(|c| c.is_ascii_digit() || c == b'.') {
                    cmd.env("DISPLAY", d);
                }
            }
            if let Ok(d) = std::env::var("WAYLAND_DISPLAY") {
                if !d.contains('/') && !d.is_empty() {
                    cmd.env("WAYLAND_DISPLAY", d);
                }
            }
            unsafe {
                cmd.pre_exec(|| {
                    if libc::syscall(
                        libc::SYS_close_range,
                        3u32,
                        u32::MAX,
                        libc::CLOSE_RANGE_CLOEXEC,
                    ) < 0
                    {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        let mut c = cmd.spawn()?;
        let input = Arc::new(Mutex::new(c.stdin.take()));
        let output = BufReader::new(c.stdout.take().unwrap());
        let child = Arc::new(Mutex::new(c));
        let deadline: Arc<Mutex<Option<Instant>>> = Arc::default();
        let mut session = Self {
            child: child.clone(),
            input: input.clone(),
            output,
            windows: BTreeMap::new(),
            pages: Default::default(),
            pending: None,
            deadline: deadline.clone(),
        };
        std::thread::Builder::new()
            .name("x-desktop-watch".into())
            .spawn(move || loop {
                {
                    let mut c = child.lock().unwrap();
                    if hold.stop.stopped() {
                        if let Ok(mut pipe) = input.try_lock() {
                            pipe.take();
                            for _ in 0..300 {
                                if !matches!(c.try_wait(), Ok(None)) {
                                    return;
                                }
                                std::thread::sleep(Duration::from_millis(5));
                            }
                        }
                        let _ = c.kill();
                        let _ = c.wait();
                        break;
                    }
                    if deadline
                        .lock()
                        .unwrap()
                        .is_some_and(|t| Instant::now() >= t)
                    {
                        let _ = c.kill();
                        let _ = c.wait();
                        break;
                    }
                    if !matches!(c.try_wait(), Ok(None)) {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(15))
            })?;
        if let Some(b) = browser {
            session.send(b.init())?;
        } else {
            session.send(json!({"op":"init","hidden":policy.hidden,"clipboard":policy.clipboard,"dialogs":policy.dialogs,"tray":policy.tray,"notification":policy.notification}))?;
        }
        Ok(session)
    }
    fn send(&mut self, request: Value) -> ResultIo<Value> {
        let seconds = if request["effect"] == 3 { 300 } else { 10 };
        *self.deadline.lock().unwrap() = Some(Instant::now() + Duration::from_secs(seconds));
        let result = self.exchange(request);
        *self.deadline.lock().unwrap() = None;
        result
    }
    fn exchange(&mut self, request: Value) -> ResultIo<Value> {
        let line = serde_json::to_vec(&request)?;
        if line.len() > 1048576 {
            return Err(bad());
        }
        {
            let mut guard = self.input.lock().unwrap();
            let input = guard.as_mut().ok_or_else(closed)?;
            input.write_all(&line)?;
            input.write_all(b"\n")?;
            input.flush()?;
        }
        let mut response = vec![];
        self.output
            .by_ref()
            .take(1048577)
            .read_until(b'\n', &mut response)?;
        if response.last() != Some(&b'\n') || response.len() > 1048576 {
            return Err(closed());
        }
        let value: Value = serde_json::from_slice(&response)?;
        match value["error"].as_str() {
            None if value.get("ok").is_some() => Ok(value["ok"].clone()),
            Some("denied") => Err(denied()),
            Some("no_desktop") => Err(io::Error::other(PlatformError("no_desktop"))),
            Some("no_engine") => Err(io::Error::other(PlatformError("no_engine"))),
            Some("no_portal") => Err(io::Error::other(PlatformError("no_portal"))),
            Some("timeout") => Err(io::ErrorKind::TimedOut.into()),
            Some("overflow") => Err(io::ErrorKind::StorageFull.into()),
            _ => Err(bad()),
        }
    }
    fn next(&mut self, browser: Option<&Browser>) -> ResultIo<Option<Vec<u8>>> {
        if self.pending.is_some() {
            return Ok(self.pending.clone());
        }
        let v = self.send(json!({"op":"next"}))?;
        if v.is_null() {
            return Ok(None);
        }
        if let Some(b) = browser {
            self.pending = self.pages.event(b, &v)?;
            return Ok(self.pending.clone());
        }
        let id = v["id"].as_i64().ok_or_else(bad)?;
        let w = self.windows.get_mut(&id).ok_or_else(closed)?;
        let rev = v["rev"].as_i64().ok_or_else(bad)?;
        let ended = v["kind"] == "closed";
        if rev > w.revision || rev < 0 || w.closing && !ended {
            return Ok(None);
        }
        let bytes = event(&v)?;
        w.sequence += 1;
        let mut out = Output(vec![0, 1]);
        out.record(|o| {
            o.i64(id as u64).i64(w.sequence).i64(rev as u64);
            o.0.extend(bytes)
        });
        if ended {
            self.windows.remove(&id);
        }
        self.pending = Some(out.0.clone());
        Ok(Some(out.0))
    }
    fn execute(
        &mut self,
        policy: &Desktop,
        member: usize,
        input: &mut Input<'_>,
    ) -> ResultIo<Vec<u8>> {
        let mut out = Output(vec![0]);
        match member {
            0 => {
                static ID: AtomicI64 = AtomicI64::new(1);
                let id = ID.fetch_add(1, Ordering::Relaxed);
                let title = text(input, 1024)?;
                let mut r = section(input)?;
                let (w, h, scale) = (coord(&mut r)?, coord(&mut r)?, coord(&mut r)?);
                if self.windows.len() >= 16
                    || !(1..=16384).contains(&w)
                    || !(1..=16384).contains(&h)
                    || !(250..=8000).contains(&scale)
                    || id <= 0
                {
                    return Err(bad());
                }
                self.send(json!({"op":"open","id":id,"title":title,"w":w,"h":h,"scale":scale}))?;
                self.windows.insert(
                    id,
                    Window {
                        revision: 0,
                        sequence: 0,
                        closing: false,
                    },
                );
                out.i64(id as u64);
            }
            2 => {
                let (id, rev, frame) = frame(input)?;
                let w = self.windows.get(&id).ok_or_else(closed)?;
                if w.closing || rev <= w.revision {
                    return Err(denied());
                }
                self.send(frame)?;
                self.windows.get_mut(&id).unwrap().revision = rev;
            }
            3 => {
                let id = int(input)?;
                let rev = int(input)?;
                let w = self.windows.get(&id).ok_or_else(closed)?;
                let (effect, mut b) = case(input)?;
                if w.closing
                    || rev == 0
                    || rev != w.revision
                    || policy.hidden
                    || !match effect {
                        1 | 2 => policy.clipboard,
                        3 => policy.dialogs,
                        _ => false,
                    }
                {
                    return Err(denied());
                }
                let data = if effect == 1 {
                    text(&mut b, 65536)?
                } else {
                    String::new()
                };
                self.send(json!({"op":"perform","id":id,"rev":rev,"effect":effect,"text":data}))?;
            }
            4 => {
                let id = int(input)?;
                if self.windows.get(&id).is_some_and(|w| !w.closing) {
                    self.send(json!({"op":"close","id":id}))?;
                    self.windows.get_mut(&id).unwrap().closing = true;
                }
            }
            _ => return Err(bad()),
        }
        Ok(out.0)
    }
}
impl Gui {
    fn run(&self, site: &Site, member: usize, data: &[u8], stop: &Stop) -> ResultIo<Vec<u8>> {
        let mut input = Input::new(data);
        let end = if member == 1 {
            Some(super::endpoint::deadline(&mut input)?)
        } else {
            None
        };
        loop {
            if stop.stopped() {
                return Err(closed());
            }
            let mut slot = self.session.lock().unwrap();
            if slot.is_none() {
                *slot = Some(Session::spawn(&self.policy, site, self.browser.as_ref())?)
            }
            let s = slot.as_mut().unwrap();
            if let Some(end) = end {
                if self.received.swap(false, Ordering::AcqRel) {
                    s.pending.take();
                }
                if let Some(bytes) = s.next(self.browser.as_ref())? {
                    if stop.stopped() {
                        return Err(closed());
                    }
                    return Ok(bytes);
                }
                drop(slot);
                if Instant::now() >= end {
                    return Ok(vec![0, 0]);
                }
                std::thread::sleep(
                    Duration::from_millis(3).min(end.saturating_duration_since(Instant::now())),
                );
            } else {
                if let Some(b) = &self.browser {
                    return s.web(b, member, &mut input);
                }
                return s.execute(&self.policy, member, &mut input);
            }
        }
    }
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn gui(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let (gui, contract, ops) = match &site.what {
            What::Gui(g) => (g, Contract::Gui, &OPS[..]),
            What::Browser(g) => (g, Contract::Browser, &web::OPS[..]),
            _ => return Err("invalid desktop grant".into()),
        };
        if *gui.owner.get_or_init(|| self.vm.id) != self.vm.id {
            return Err("the desktop has to be granted again".into());
        }
        let gui = gui.clone();
        let data = contract.abi().1.encode(input, mem)?;
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let work = net::io().spawn_blocking(move || {
            let permit = if member == 1 {
                match gui.receiver.clone().try_acquire_owned() {
                    Ok(permit) => Some(permit),
                    Err(_) => {
                        return (
                            turn,
                            problem(ops[1], io::ErrorKind::ResourceBusy.into(), None, None),
                            None,
                        )
                    }
                }
            } else {
                None
            };
            let result = gui
                .run(&site, member, &data, &turn.stop)
                .unwrap_or_else(|e| problem(ops[member], e, None, None));
            let ack = permit
                .filter(|_| result.starts_with(&[0, 1]))
                .map(|p| (p, gui.received.clone()));
            (turn, result, ack)
        });
        let (turn, data, ack) = work.await.map_err(|e| e.to_string())?;
        if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
            return Ok(Reply::Cancelled);
        }
        if let Some((permit, ack)) = ack {
            self.delivery = Some(Delivery(Some(Pending::Notice(turn, permit, ack))));
        } else {
            self.native_delivery = Some(turn);
        }
        Ok(Reply::Done(data))
    }
}
