use super::*;
use std::{
    fs::File,
    io,
    sync::atomic::{AtomicBool, Ordering},
};
use system::{choice, SystemError};
use x_files::{RawCode, Retry, Source};
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(unix, path = "linux.rs")]
mod platform;
mod terminal;
pub use terminal::Stdio;

/// An explicitly supplied time-zone table. Times are Unix nanoseconds.
pub struct Zone {
    pub name: String,
    pub version: String,
    pub start: i64,
    pub end: i64,
    pub initial: i64,
    pub transitions: Vec<(i64, i64)>,
}

/// No implicit process handles. Supply exclusively owned synchronous streams.
#[derive(Default)]
pub struct Console {
    pub input: Option<File>,
    pub output: Option<File>,
    pub diagnostic: Option<File>,
}

pub(super) struct Endpoints {
    files: [Option<File>; 3],
    disabled: AtomicBool,
    serial: [Arc<Semaphore>; 3],
    owner: OnceLock<StrandId>,
}
impl Endpoints {
    fn new(ports: Console) -> Self {
        Self {
            files: [ports.input, ports.output, ports.diagnostic],
            disabled: AtomicBool::new(false),
            serial: std::array::from_fn(|_| Arc::new(Semaphore::new(1))),
            owner: OnceLock::new(),
        }
    }
}
pub(super) struct Clock {
    start: Instant,
    zones: Vec<Zone>,
    /// 只给第一次用它的那一代。为空时各代都能用。
    owner: Option<OnceLock<StrandId>>,
}
impl Clock {
    /// 没有时区表，换版本以后接着用。
    pub(super) fn shared() -> Self {
        Self {
            start: Instant::now(),
            zones: vec![],
            owner: None,
        }
    }
}

impl Runtime {
    pub fn allow_clock(
        &self,
        strand: &str,
        key: &str,
        zones: Vec<Zone>,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant the real clock".into());
        }
        let mut seen = std::collections::HashSet::new();
        for z in &zones {
            if !seen.insert(&z.name)
                || z.name.is_empty()
                || z.version.is_empty()
                || z.name.len() > 256
                || z.version.len() > 256
                || z.start >= z.end
                || !(-1439..=1439).contains(&z.initial)
                || z.transitions.len() > 8192
            {
                return Err("invalid time zone rules".into());
            }
            let mut last = z.start;
            for &(at, m) in &z.transitions {
                if at <= last || at >= z.end || !(-1439..=1439).contains(&m) {
                    return Err("invalid time zone transition".into());
                }
                last = at;
            }
        }
        self.install_allowed(
            strand,
            key,
            What::Clock(Clock {
                start: Instant::now(),
                zones,
                owner: Some(OnceLock::new()),
            }),
            false,
            wait,
        )
    }
    pub fn allow_console(
        &self,
        strand: &str,
        key: &str,
        ports: Console,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant the real standard streams".into());
        }
        let streams = Arc::new(Endpoints::new(ports));
        self.install_allowed(strand, key, What::Console(streams), false, wait)
    }
}
fn failure(
    op: &'static str,
    kind: u32,
    err: Option<&io::Error>,
    bytes: Option<(u64, Option<u64>)>,
) -> Vec<u8> {
    let mut out = Output(vec![1]);
    let raw = err
        .and_then(io::Error::raw_os_error)
        .map_or(RawCode::Absent, |code| RawCode::Value {
            code: code as u32,
            domain: if cfg!(windows) {
                x_files::Domain::Win32
            } else {
                x_files::Domain::Errno
            },
        });
    SystemError {
        operation: op,
        source: if err.is_some() {
            Source::System
        } else if kind == 4 {
            Source::Policy
        } else {
            Source::Library
        },
        raw,
        bytes: bytes.map(|(req, got)| (Some(req), got)),
        outcome_known: !matches!(bytes, Some((_, None))),
        retry: Retry::No,
    }
    .write(&mut out, |o| {
        if let Some(e) = err {
            system::kind(o, x_files::Reason::Io(e.kind()))
        } else {
            choice(o, kind)
        }
    });
    out.0
}

fn year_start(year: i64) -> i128 {
    let y = i128::from(year) - 1;
    (365 * y + y / 4 - y / 100 + y / 400 - 719162) * 86_400_000_000_000
}
impl Clock {
    fn tick(&self) -> i64 {
        self.start.elapsed().as_nanos().min(i64::MAX as u128) as i64
    }
    async fn call(
        &self,
        member: usize,
        input: &mut Input<'_>,
        stop: &Stop,
    ) -> Result<Vec<u8>, String> {
        let mut out = Output::default();
        match member {
            0 => {
                let name = input.string().ok_or("invalid time zone name")?;
                let year = input.i64().ok_or("invalid year")?;
                const EDGE: i128 = 1439 * 60_000_000_000;
                let Some(z) = self.zones.iter().find(|z| {
                    z.name == name
                        && (1678..=2261).contains(&year)
                        && i128::from(z.start) <= year_start(year) - EDGE
                        && i128::from(z.end) >= year_start(year + 1) + EDGE
                }) else {
                    return Ok(failure("clock.zone", 0, None, None));
                };
                out.0.push(0);
                out.record(|o| {
                    o.string(&z.name).string(&z.version);
                    for n in [z.start, z.end] {
                        o.record(|v| {
                            v.i64(n as u64);
                        });
                    }
                    o.i64(z.initial as u64)
                        .list(&z.transitions, |row, &(at, m)| {
                            // list 已包好 Transition，只为嵌套的 Instant 写长度。
                            row.record(|v| {
                                v.i64(at as u64);
                            });
                            row.i64(m as u64);
                        });
                });
            }
            1 => {
                out.i64(self.tick() as u64);
            }
            2 => {
                let deadline = input
                    .bytes()
                    .and_then(|v| Input::new(&v).i64())
                    .ok_or("invalid deadline")?;
                if deadline < 0 {
                    return Ok(failure("clock.sleep_until", 7, None, None));
                }
                loop {
                    let now = self.tick();
                    if now >= deadline {
                        out.0.push(0);
                        out.i64(now as u64);
                        break;
                    }
                    let remaining = Duration::from_nanos((deadline - now) as u64)
                        .min(Duration::from_secs(86400));
                    let timer = {
                        let _guard = net::io().enter();
                        tokio::time::sleep(remaining)
                    };
                    if stop.until(timer).await.is_none() {
                        break;
                    }
                }
            }
            _ => return Err("unknown clock member".into()),
        }
        Ok(out.0)
    }
}

const MAX: usize = 4 << 20;
struct Request {
    member: usize,
    stream: usize,
    mode: usize,
    data: Vec<u8>,
}
impl Request {
    fn decode(
        member: usize,
        input: &mut Input<'_>,
        files: &[Option<File>; 3],
    ) -> Result<Self, Vec<u8>> {
        let op = [
            "console.info",
            "console.read",
            "console.write",
            "console.flush",
        ][member];
        let invalid = || failure(op, 7, None, None);
        let stream = if member == 1 {
            0
        } else {
            let v = input.count().ok_or_else(invalid)?;
            input.bytes().ok_or_else(invalid)?;
            v
        };
        if files.get(stream).is_none_or(Option::is_none) || (member >= 2 && stream == 0) {
            return Err(failure(op, 4, None, None));
        }
        let mut mode = 0;
        let mut data = Vec::new();
        if member == 1 {
            let len = input.i64().ok_or_else(invalid)?;
            if !(0..=MAX as i64).contains(&len) {
                return Err(invalid());
            }
            mode = input.count().ok_or_else(invalid)?;
            if mode > 2 {
                return Err(invalid());
            }
            data.resize(len as usize, 0);
        } else if member == 2 {
            let count = input.count().ok_or_else(invalid)?;
            if count > 1024 {
                return Err(invalid());
            }
            for _ in 0..count {
                let len = input.count().ok_or_else(invalid)?;
                if len > MAX - data.len() {
                    return Err(invalid());
                }
                data.extend_from_slice(input.take(len).ok_or_else(invalid)?);
            }
        }
        Ok(Self {
            member,
            stream,
            mode,
            data,
        })
    }

    fn run(mut self, ports: &Endpoints, stop: &Stop) -> Vec<u8> {
        let op = [
            "console.info",
            "console.read",
            "console.write",
            "console.flush",
        ][self.member];
        let f = ports.files[self.stream].as_ref().unwrap();
        if ports.disabled.load(Ordering::Acquire) || stop.stopped() {
            return failure(op, 14, None, None);
        }
        let mut out = Output(vec![0]);
        let info = match platform::info(f) {
            Ok(i) => i,
            Err(e) => return failure(op, 18, Some(&e), None),
        };
        if self.member == 0 {
            if let Some(size) = info {
                out.u32(1).record(|o| {
                    o.option(&size, |o, &(w, h)| {
                        o.record(|o| {
                            o.i64(w).i64(h);
                        })
                    });
                    o.0.push(0); // No color without a separate capability.
                });
            } else {
                choice(&mut out, 0)
            }
            return out.0;
        }
        if self.member == 3 {
            // std::fs::File has no user-space write buffer.
            return out.0;
        }
        if self.mode != 0 && info.is_none() {
            return failure(op, 3, None, None);
        }
        let read = self.member == 1;
        // Console modes can be shared by more than one authorized descriptor.
        static INPUT: Mutex<()> = Mutex::new(());
        let _mode_guard = if read && info.is_some() && !self.data.is_empty() {
            let Ok(guard) = INPUT.try_lock() else {
                return failure(op, 5, None, None);
            };
            Some(guard)
        } else {
            None
        };
        let len = self.data.len() as u64;
        let n = if len == 0 {
            0
        } else {
            let (result, restore) = platform::transfer(f, read, self.mode, &mut self.data, stop);
            if let Some(e) = restore {
                ports.disabled.store(true, Ordering::Release);
                return failure(op, 18, Some(&e), Some((len, result.ok().map(|n| n as u64))));
            }
            match result {
                Ok(0) if !read => return failure(op, 18, None, Some((len, Some(0)))),
                Ok(n) => n,
                Err(e) => return failure(op, 18, Some(&e), Some((len, Some(0)))),
            }
        };
        if read {
            out.record(|o| {
                o.bytes(&self.data[..n]);
                o.0.push((n == 0 && len != 0).into());
            });
        } else {
            out.i64(n as u64);
        }
        out.0
    }
}

impl Call<'_> {
    pub(super) async fn stream_or_clock(
        &mut self,
        site: Arc<Site>,
        contract: Contract,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let data = contract.abi().1.encode(input, mem)?;
        let mut input = Input::new(&data);
        let (response, turn) = match &site.what {
            What::Clock(clock) => {
                let owner = clock.owner.as_ref();
                if owner.is_some_and(|o| *o.get_or_init(|| self.vm.id) != self.vm.id) {
                    return Err("the clock has to be granted again".into());
                }
                (clock.call(member, &mut input, &turn.stop).await?, turn)
            }
            What::Console(_) | What::Stdio(_) => {
                let ports = match &site.what {
                    What::Stdio(stdio) => {
                        // 和 std.cli.Terminal 混着用时，先写的先看到。
                        if stdio.flush(&turn.stop).await?.is_none() {
                            return Ok(Reply::Cancelled);
                        }
                        &stdio.streams
                    }
                    What::Console(ports) => {
                        if *ports.owner.get_or_init(|| self.vm.id) != self.vm.id {
                            return Err("the standard streams have to be granted again".into());
                        }
                        ports
                    }
                    _ => unreachable!(),
                };
                match Request::decode(member, &mut input, &ports.files) {
                    Err(err) => (err, turn),
                    Ok(req) => {
                        static LIMIT: Semaphore = Semaphore::const_new(16);
                        let stop = turn.stop.clone();
                        let Some(Ok(serial)) = stop
                            .until(ports.serial[req.stream].clone().acquire_owned())
                            .await
                        else {
                            return Ok(Reply::Cancelled);
                        };
                        let Some(Ok(permit)) = stop.until(LIMIT.acquire()).await else {
                            return Ok(Reply::Cancelled);
                        };
                        let ports = ports.clone();
                        let mut work = net::io().spawn_blocking(move || {
                            let _permits = (serial, permit);
                            let result = req.run(&ports, &turn.stop);
                            (result, turn)
                        });
                        match stop.until(&mut work).await {
                            None => work.await,
                            Some(r) => r,
                        }
                        .map_err(|e| e.to_string())?
                    }
                }
            }
            _ => return Err("invalid grant for the standard streams or the clock".into()),
        };
        if turn.stop.stopped() || self.interrupted() || !turn.accepts(self.undo) {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(Reply::Done(response))
    }
}
