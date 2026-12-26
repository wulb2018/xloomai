//! A single supervisor owns the child until reaping. Readers keep draining
//! both pipes even if the caller waits for completion first.
use super::{Cause, Detail, Empty, Exit, Program, Reason, Stage, LONGEST};
use std::{
    collections::VecDeque,
    ffi::OsString,
    fs::File,
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
#[cfg(unix)]
mod linux;
#[cfg(unix)]
use linux as os;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as os;
pub(crate) type Size = (u16, u16);
pub(crate) struct Request {
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, Option<OsString>)>,
    pub directory: Option<String>,
    pub terminal: Option<Size>,
    pub mode: u32,
    pub limit: Duration,
    pub capacity: usize,
}
pub(crate) struct Grant {
    pub program: Program,
    pub signals: bool,
    pub keys: Vec<OsString>,
}
#[derive(Clone, Copy)]
pub(crate) struct Done {
    pub status: Option<Exit>,
    pub reason: Option<u32>,
    pub cut: [bool; 2],
}
#[derive(Default)]
struct Stream {
    bytes: VecDeque<u8>,
    cut: bool,
    eof: bool,
}
#[derive(Default)]
struct State {
    streams: [Stream; 2],
    failure: Option<ErrorKind>,
    done: Option<Done>,
    stop: Option<u32>,
    exited: bool,
}
pub(crate) enum Chunk {
    Data(Vec<u8>),
    Timeout,
    Eof(bool),
}
#[derive(Clone, Copy)]
pub(crate) enum Action {
    Signal(u32, bool),
    Resize(Size),
}
type Control = (Action, mpsc::Sender<io::Result<()>>);
pub(crate) struct Session {
    pub pid: u32,
    pub mode: u32,
    pub terminal: Option<Size>,
    state: Arc<Mutex<State>>,
    input: Option<File>,
    send: mpsc::Sender<Control>,
    worker: Option<thread::JoinHandle<()>>,
}
fn bad() -> io::Error {
    ErrorKind::InvalidInput.into()
}
fn unavailable() -> io::Error {
    ErrorKind::Unsupported.into()
}
fn closed() -> io::Error {
    ErrorKind::BrokenPipe.into()
}
fn valid(s: &OsString) -> bool {
    !s.as_encoded_bytes().contains(&0)
}
impl Grant {
    pub fn validate(&self, r: &Request) -> Result<(), Box<Detail>> {
        let invalid = || Detail::before(Stage::Arguments, Cause::library(Reason::InvalidArgument));
        if !(1..=4194304).contains(&r.capacity)
            || r.limit.is_zero()
            || r.limit > LONGEST
            || r.mode > 2
            || r.directory.as_deref() == Some("")
            || r.args.iter().any(|a| !valid(a))
        {
            return Err(Box::new(invalid()));
        }
        if cfg!(unix) && r.mode == 2 {
            return Err(Box::new(Detail::before(
                Stage::Arguments,
                Cause::io(&unavailable()),
            )));
        }
        if r.args.len() > 4096 || r.env.len() > 256 {
            return Err(Box::new(Detail::before(
                Stage::Arguments,
                Cause::library(Reason::TooLarge),
            )));
        }
        for (i, (k, v)) in r.env.iter().enumerate() {
            if !valid(k)
                || k.is_empty()
                || k.as_encoded_bytes().contains(&b'=')
                || v.as_ref().is_some_and(|v| !valid(v))
                || r.env[..i].iter().any(|(p, _)| os::same(k, p))
            {
                return Err(Box::new(invalid()));
            }
            if !self.keys.iter().any(|p| os::same(k, p)) {
                return Err(Box::new(Detail::before(Stage::Arguments, Cause::denied())));
            }
        }
        Ok(())
    }
}
impl Session {
    pub fn start(
        grant: &Grant,
        r: Request,
        directory: Option<PathBuf>,
        cancel: impl Fn() -> bool + Send + 'static,
    ) -> Result<Self, Box<Detail>> {
        let empty = if directory.is_none() {
            Some(Empty::new().map_err(|e| Detail::before(Stage::Temporary, Cause::io(&e)))?)
        } else {
            None
        };
        let path = directory.unwrap_or_else(|| empty.as_ref().unwrap().0.clone());
        if cancel() {
            return Err(Box::new(Detail::before(
                Stage::Start,
                Cause::library(Reason::Cancelled),
            )));
        }
        let program = grant.program.path.clone();
        let (ready, opened) = mpsc::channel();
        let (mode, terminal) = (r.mode, r.terminal);
        let state = Arc::new(Mutex::new(State::default()));
        let (send, commands) = mpsc::channel::<Control>();
        let shared = state.clone();
        let signals = grant.signals;
        let worker = thread::Builder::new()
            .name("x-session".into())
            .spawn(move || {
                let _empty = empty;
                // Linux parent-death notification tracks the spawning thread.
                // Spawn on the supervisor, never on a retiring pool worker.
                if cancel() {
                    let _ = ready.send(Err(Box::new(Detail::before(
                        Stage::Start,
                        Cause::library(Reason::Cancelled),
                    ))));
                    return;
                }
                let deadline = Instant::now() + r.limit;
                let mut process = match os::Process::start(&program, &path, &r) {
                    Ok(process) => process,
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return;
                    }
                };
                if ready
                    .send(Ok((process.pid(), process.input.take())))
                    .is_err()
                {
                    return;
                }
                let mut readers = vec![];
                for (i, pipe) in process.output.iter_mut().enumerate() {
                    let Some(pipe) = pipe.take() else {
                        shared.lock().unwrap().streams[i].eof = true;
                        continue;
                    };
                    let state = shared.clone();
                    match thread::Builder::new()
                        .name("x-drain".into())
                        .spawn(move || drain(pipe, state, i, r.capacity, r.terminal.is_some()))
                    {
                        Ok(worker) => readers.push(worker),
                        Err(e) => {
                            let mut s = shared.lock().unwrap();
                            s.failure = Some(e.kind());
                            s.stop.get_or_insert(5);
                        }
                    }
                }
                let status = loop {
                    match process.poll() {
                        Ok(Some(status)) => break status,
                        Err(e) => {
                            shared.lock().unwrap().failure = Some(e.kind());
                            break process.kill_wait();
                        }
                        _ => {}
                    }
                    let stop = {
                        let mut s = shared.lock().unwrap();
                        if cancel() {
                            s.stop.get_or_insert(2);
                        }
                        if Instant::now() >= deadline {
                            s.stop.get_or_insert(1);
                        }
                        s.stop.is_some()
                    };
                    if stop {
                        break process.kill_wait();
                    }
                    match commands.recv_timeout(Duration::from_millis(4)) {
                        Ok((action, reply)) => {
                            let result = match action {
                                Action::Signal(_, _) if !signals => {
                                    Err(ErrorKind::PermissionDenied.into())
                                }
                                Action::Signal(signal, group) => process.signal(signal, group),
                                Action::Resize(size) => process.resize(size),
                            };
                            let _ = reply.send(result);
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break process.kill_wait(),
                        _ => {}
                    }
                };
                shared.lock().unwrap().exited = true;
                drop(commands);
                process.finish();
                let until = Instant::now() + Duration::from_secs(2);
                for reader in readers {
                    while !reader.is_finished() {
                        if Instant::now() >= until {
                            shared.lock().unwrap().failure = Some(ErrorKind::TimedOut);
                            os::cancel_read(&reader);
                        }
                        thread::sleep(Duration::from_millis(2));
                    }
                    if reader.join().is_err() {
                        shared.lock().unwrap().failure = Some(ErrorKind::Other)
                    }
                }
                let mut s = shared.lock().unwrap();
                s.done = Some(Done {
                    status,
                    reason: s.stop,
                    cut: [s.streams[0].cut, s.streams[1].cut],
                });
            })
            .map_err(|e| Detail::before(Stage::Worker, Cause::io(&e)))?;
        let (pid, input) = match opened.recv() {
            Ok(Ok(result)) => result,
            Ok(Err(e)) => {
                let _ = worker.join();
                return Err(e);
            }
            Err(_) => {
                let _ = worker.join();
                return Err(Box::new(Detail::lost_worker()));
            }
        };
        Ok(Self {
            pid,
            mode,
            terminal,
            state,
            input,
            send,
            worker: Some(worker),
        })
    }
}
fn drain(mut pipe: File, state: Arc<Mutex<State>>, i: usize, cap: usize, terminal: bool) {
    let mut buf = [0; 16384];
    loop {
        if state.lock().unwrap().failure.is_some() {
            return;
        }
        match pipe.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let mut s = state.lock().unwrap();
                let stream = &mut s.streams[i];
                let keep = n.min(cap - stream.bytes.len());
                stream.cut |= keep < n;
                stream.bytes.extend(&buf[..keep]);
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(2)),
            Err(e) if os::eof(&e, terminal) => break,
            Err(e) => {
                let mut s = state.lock().unwrap();
                s.failure = Some(e.kind());
                s.stop.get_or_insert(5);
                return;
            }
        }
    }
    state.lock().unwrap().streams[i].eof = true;
}
impl Session {
    pub fn stop(&self, reason: u32) {
        let mut s = self.state.lock().unwrap();
        if !s.exited {
            s.stop.get_or_insert(reason);
        }
    }
    pub fn action(&mut self, action: Action) -> io::Result<()> {
        let (tx, rx) = mpsc::channel();
        self.send.send((action, tx)).map_err(|_| closed())?;
        rx.recv().map_err(|_| closed())??;
        if let Action::Resize(size) = action {
            self.terminal = Some(size)
        }
        Ok(())
    }
    pub fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > 4194304 {
            return Err(bad());
        }
        if data.is_empty() {
            return Ok(0);
        }
        if self.state.lock().unwrap().exited {
            return Err(closed());
        }
        let input = self.input.as_mut().ok_or_else(closed)?;
        let n = os::write(input, &data[..data.len().min(4096)], &self.state)?;
        if n == 0 {
            return Err(ErrorKind::WriteZero.into());
        }
        Ok(n)
    }
    pub fn close_input(&mut self) -> io::Result<()> {
        if self.terminal.is_some() {
            return Err(unavailable());
        }
        self.input.take();
        Ok(())
    }
    pub fn read(
        &self,
        channel: usize,
        len: usize,
        ms: u64,
        cancel: impl Fn() -> bool,
    ) -> io::Result<Chunk> {
        if !(1..=4194304).contains(&len) || channel > 2 || (channel == 2) != self.terminal.is_some()
        {
            return Err(bad());
        }
        let i = channel % 2;
        Ok(self
            .wait(ms, cancel, |s| {
                let stream = &s.streams[i];
                if !stream.bytes.is_empty() {
                    Some(Chunk::Data(
                        stream.bytes.iter().take(len).copied().collect(),
                    ))
                } else if stream.eof {
                    Some(Chunk::Eof(stream.cut))
                } else {
                    None
                }
            })?
            .unwrap_or(Chunk::Timeout))
    }
    pub fn consume(&self, key: u64) {
        let n = key as u32 as usize;
        self.state.lock().unwrap().streams[(key >> 32) as usize]
            .bytes
            .drain(..n);
    }
    pub fn join(&self, ms: u64, cancel: impl Fn() -> bool) -> io::Result<Option<Done>> {
        self.wait(ms, cancel, |s| s.done)
    }
    fn wait<T>(
        &self,
        ms: u64,
        cancel: impl Fn() -> bool,
        pick: impl Fn(&State) -> Option<T>,
    ) -> io::Result<Option<T>> {
        if ms > 60000 {
            return Err(bad());
        }
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            if cancel() {
                return Err(ErrorKind::Interrupted.into());
            }
            {
                let s = self.state.lock().unwrap();
                if let Some(kind) = s.failure {
                    return Err(kind.into());
                }
                if let Some(v) = pick(&s) {
                    return Ok(Some(v));
                }
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            thread::sleep(left.min(Duration::from_millis(3)))
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop(4);
        self.input.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
