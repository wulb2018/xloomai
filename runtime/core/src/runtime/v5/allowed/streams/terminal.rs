//! std.cli.Terminal：普通命令行程序的标准输入输出（spec/run.md 3.1）。
//!
//! 读和写各有一个常驻线程，调用只等它的答复。取消只是不再等：写好的照样送出，
//! 读到的留在缓冲里给下一次读，所以不用打断系统调用，也不会丢内容。
use super::*;
use std::io::{IsTerminal, Read, Write};
use std::sync::mpsc;
use tokio::sync::oneshot;

/// 攒到这么多就送出去。
const FULL: usize = 64 << 10;
/// 一行、一次读取最多这么长。
const LONGEST: usize = 4 << 20;

type Done<T> = oneshot::Sender<io::Result<T>>;
type Wait<T> = oneshot::Receiver<io::Result<T>>;

/// 宿主进程的标准输入输出。几根线、几个依赖都用同一份，缓冲才不会各有各的。
pub struct Stdio {
    input: Arc<tokio::sync::Mutex<Source>>,
    output: Sink,
    errors: Sink,
    /// 还没有送出的标准输出。
    pending: Mutex<Vec<u8>>,
    /// 标准输出是终端。
    shown: bool,
    /// 标准输出归程序，对方不读了程序就该结束。
    program: bool,
    closed: AtomicBool,
    /// 宿主改过的终端设置，退出时还原。
    ansi: Mutex<platform::Ansi>,
    /// 给 std.system.Console 的那一份。
    pub(super) streams: Arc<Endpoints>,
}

impl Stdio {
    /// 一个进程只建一份。`program` 表示标准输入输出归程序（`xhost --start`）：
    /// 对方关掉了标准输出时不报错，由宿主看 [`Stdio::closed`] 来结束它。
    pub fn new(program: bool) -> Arc<Self> {
        Arc::new(Self {
            input: Arc::default(),
            output: Sink::new("x-stdout", |data, rest| {
                let mut out = io::stdout().lock();
                out.write_all(&shown(data, rest, io::stdout().is_terminal()))?;
                out.flush()
            }),
            errors: Sink::new("x-stderr", |data, rest| {
                io::stderr().write_all(&shown(data, rest, io::stderr().is_terminal()))
            }),
            pending: Mutex::default(),
            shown: io::stdout().is_terminal(),
            program,
            closed: AtomicBool::new(false),
            ansi: Mutex::new(platform::Ansi::enable()),
            streams: Arc::new(Endpoints::new(platform::standard())),
        })
    }

    /// 读标准输出的一方已经走了。
    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// 还原终端的设置。进程退出以前调用。
    pub fn restore(&self) {
        self.ansi.lock().unwrap().restore();
    }

    /// 把攒着的都送出去，等它写完。`stop` 返回 true 时不再等。
    pub fn finish(&self, stop: impl Fn() -> bool) -> Result<(), String> {
        for (sink, mut wait) in [
            (true, self.send(|_| true).unwrap()),
            (false, self.errors.send(vec![])),
        ] {
            loop {
                match wait.try_recv() {
                    Ok(Err(e)) if sink && e.kind() != io::ErrorKind::BrokenPipe => {
                        return Err(format!("cannot write standard output: {e}"))
                    }
                    Err(oneshot::error::TryRecvError::Empty) if !stop() => {
                        std::thread::sleep(Duration::from_millis(1))
                    }
                    _ => break,
                }
            }
        }
        Ok(())
    }

    /// 改过缓冲以后，`ready` 说要送就全部送出。顺序在锁里定下来。
    fn send(&self, ready: impl FnOnce(&mut Vec<u8>) -> bool) -> Option<Wait<()>> {
        let mut pending = self.pending.lock().unwrap();
        ready(&mut pending).then(|| self.output.send(std::mem::take(&mut pending)))
    }

    /// 等写完。取消时为空。
    async fn wrote(&self, wait: Option<Wait<()>>, stop: &Stop) -> Result<Option<()>, String> {
        let Some(wait) = wait else {
            return Ok(Some(()));
        };
        let error = match stop.until(wait).await {
            None => return Ok(None),
            Some(Ok(Ok(()))) => return Ok(Some(())),
            Some(Ok(Err(e))) => e,
            Some(Err(_)) => io::Error::other("the writing thread is gone"),
        };
        if self.program && error.kind() == io::ErrorKind::BrokenPipe {
            self.closed.store(true, Ordering::Release);
            // 不再往下执行，等宿主来拆。
            stop.until(std::future::pending::<()>()).await;
            return Ok(None);
        }
        Err(format!("cannot write standard output: {error}"))
    }

    /// 等输入以前先送出提示语。
    pub(super) async fn flush(&self, stop: &Stop) -> Result<Option<()>, String> {
        self.wrote(self.send(|p| !p.is_empty()), stop).await
    }

    async fn call(
        &self,
        member: usize,
        mut input: Input<'_>,
        stop: &Stop,
    ) -> Result<Option<Output>, String> {
        let mut out = Output::default();
        match member {
            0 | 2 => {
                let data = input.bytes().ok_or("invalid text to write")?;
                let wait = self.send(|pending| {
                    pending.extend(&data);
                    !pending.is_empty() && (self.shown || pending.len() >= FULL)
                });
                drop(data);
                if self.wrote(wait, stop).await?.is_none() {
                    return Ok(None);
                }
            }
            1 => {
                let data = input.bytes().ok_or("invalid text to write")?;
                // 标准错误没有人看时，程序照常运行。
                if stop.until(self.errors.send(data)).await.is_none() {
                    return Ok(None);
                }
            }
            3 | 4 => {
                let max = match member {
                    4 => usize::try_from(input.i64().ok_or("invalid length to read")?)
                        .map_err(|_| "`max` cannot be negative")?,
                    _ => 0,
                };
                if member == 4 && max == 0 {
                    out.bytes(&[]);
                    return Ok(Some(out));
                }
                let mut source = match self.input.clone().try_lock_owned() {
                    Ok(source) => source,
                    Err(_) => {
                        // 另一根线可能正在等用户打字，等锁以前也要送出自己的提示语。
                        if self.flush(stop).await?.is_none() {
                            return Ok(None);
                        }
                        let Some(source) = stop.until(self.input.clone().lock_owned()).await else {
                            return Ok(None);
                        };
                        source
                    }
                };
                if member == 3 {
                    let Some(line) = source.line(self, stop).await? else {
                        return Ok(None);
                    };
                    let line = line.map(|l| String::from_utf8_lossy(&l).into_owned());
                    out.option(&line, |o, s| {
                        o.string(s);
                    });
                } else {
                    let Some(data) = source.some(max.min(LONGEST), self, stop).await? else {
                        return Ok(None);
                    };
                    out.bytes(&data);
                }
            }
            5 => out.0.push(self.shown.into()),
            _ => return Err("unknown terminal member".into()),
        }
        Ok(Some(out))
    }
}

/// 一个方向的写线程，第一次用到时才启动。
struct Sink {
    name: &'static str,
    write: fn(Vec<u8>, &mut Vec<u8>) -> io::Result<()>,
    jobs: OnceLock<mpsc::Sender<(Vec<u8>, Done<()>)>>,
}
impl Sink {
    fn new(name: &'static str, write: fn(Vec<u8>, &mut Vec<u8>) -> io::Result<()>) -> Self {
        Self {
            name,
            write,
            jobs: OnceLock::new(),
        }
    }
    fn send(&self, data: Vec<u8>) -> Wait<()> {
        let jobs = self.jobs.get_or_init(|| {
            let (jobs, list) = mpsc::channel::<(Vec<u8>, Done<()>)>();
            let write = self.write;
            let work = move || {
                let mut rest = vec![];
                for (data, done) in list {
                    let _ = done.send(write(data, &mut rest));
                }
            };
            // 启动不了时通道随即关闭，等的一方会得到错误。
            let _ = std::thread::Builder::new()
                .name(self.name.into())
                .spawn(work);
            jobs
        });
        let (done, wait) = oneshot::channel();
        let _ = jobs.send((data, done));
        wait
    }
}

/// Windows 的终端只收 Unicode，不是 UTF-8 的字节换成 U+FFFD。一个字可能分两次写，没写完的留到下次。
fn shown(data: Vec<u8>, rest: &mut Vec<u8>, terminal: bool) -> Vec<u8> {
    if !(cfg!(windows) && terminal) {
        return data;
    }
    rest.extend(data);
    let mut text = String::new();
    loop {
        match std::str::from_utf8(rest) {
            Ok(all) => {
                text.push_str(all);
                rest.clear();
                return text.into();
            }
            Err(e) => {
                let good = e.valid_up_to();
                text.push_str(std::str::from_utf8(&rest[..good]).unwrap());
                let Some(bad) = e.error_len() else {
                    rest.drain(..good);
                    return text.into();
                };
                text.push(char::REPLACEMENT_CHARACTER);
                rest.drain(..good + bad);
            }
        }
    }
}

/// 读进来还没有交给程序的内容。
#[derive(Default)]
struct Source {
    buffer: Vec<u8>,
    at: usize,
    ended: bool,
    /// 已经开始的一次读。等它的调用取消了，下一次接着等。
    reading: Option<Wait<Vec<u8>>>,
    jobs: Option<mpsc::Sender<Done<Vec<u8>>>>,
}
impl Source {
    fn rest(&self) -> &[u8] {
        &self.buffer[self.at..]
    }
    fn take(&mut self, n: usize) -> Vec<u8> {
        let data = self.rest()[..n].to_vec();
        self.at += n;
        data
    }

    /// 再读一些。没有更多时为 false，取消时为空。
    async fn more(&mut self, out: &Stdio, stop: &Stop) -> Result<Option<bool>, String> {
        if self.ended {
            return Ok(Some(false));
        }
        // 上次读被取消时，接着等同一次读取也要先送出提示语。
        if out.flush(stop).await?.is_none() {
            return Ok(None);
        }
        let wait = match &mut self.reading {
            Some(wait) => wait,
            none => {
                let (done, wait) = oneshot::channel();
                let jobs = self.jobs.get_or_insert_with(reader);
                let _ = jobs.send(done);
                none.insert(wait)
            }
        };
        let Some(read) = stop.until(wait).await else {
            return Ok(None);
        };
        self.reading = None;
        let data = read
            .unwrap_or_else(|_| Err(io::Error::other("the reading thread is gone")))
            .map_err(|e| format!("cannot read standard input: {e}"))?;
        self.ended = data.is_empty();
        self.buffer.drain(..self.at);
        self.at = 0;
        self.buffer.extend(data);
        Ok(Some(!self.ended))
    }

    /// 一行，不含行尾的换行。没有更多内容时里层为空，取消时外层为空。
    async fn line(&mut self, out: &Stdio, stop: &Stop) -> Result<Option<Option<Vec<u8>>>, String> {
        let mut seen = 0;
        let (size, ending) = loop {
            let found = self.rest()[seen..].iter().position(|b| *b == b'\n');
            if let Some(i) = found {
                break (seen + i, 1);
            }
            seen = self.rest().len();
            // 多出来的一个可能是 \r。
            if seen > LONGEST + 1 {
                break (seen, 0);
            }
            match self.more(out, stop).await? {
                None => return Ok(None),
                Some(true) => {}
                Some(false) if seen == 0 => return Ok(Some(None)),
                Some(false) => break (seen, 0),
            }
        };
        let cr = ending == 1 && size > 0 && self.rest()[size - 1] == b'\r';
        if size - usize::from(cr) > LONGEST {
            return Err("a line of standard input is longer than 4 MiB".into());
        }
        let mut line = self.take(size);
        line.truncate(size - usize::from(cr));
        self.at += ending;
        Ok(Some(Some(line)))
    }

    /// 最多 `max` 个字节，有多少给多少。
    async fn some(
        &mut self,
        max: usize,
        out: &Stdio,
        stop: &Stop,
    ) -> Result<Option<Vec<u8>>, String> {
        if self.rest().is_empty() && max != 0 && self.more(out, stop).await?.is_none() {
            return Ok(None);
        }
        Ok(Some(self.take(max.min(self.rest().len()))))
    }
}

/// 读标准输入的线程，来一次请求读一次。
fn reader() -> mpsc::Sender<Done<Vec<u8>>> {
    let (jobs, list) = mpsc::channel::<Done<Vec<u8>>>();
    let _ = std::thread::Builder::new()
        .name("x-stdin".into())
        .spawn(move || {
            let mut buffer = vec![0; FULL];
            for done in list {
                let read = loop {
                    match io::stdin().lock().read(&mut buffer) {
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        read => break read,
                    }
                };
                let _ = done.send(read.map(|n| buffer[..n].to_vec()));
            }
        });
    jobs
}

impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn terminal(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Stdio(stdio) = &site.what else {
            return Err("invalid terminal grant".into());
        };
        // 读可能一直等着，不占这次放行的名额，否则写也会排在它后面。
        let stop = Arc::new(self.stop.child(None));
        let Some(turn) = site.gate.enter(self.undo, stop, None) else {
            return Ok(Reply::Cancelled);
        };
        let data = Contract::Terminal.abi().1.encode(input, mem)?;
        let done = match stdio.call(member, Input::new(&data), &turn.stop).await {
            Ok(Some(out)) => out.0,
            Ok(None) => return Ok(Reply::Cancelled),
            Err(why) => return Ok(Reply::Broken(why)),
        };
        if turn.stop.stopped() || self.interrupted() || !turn.accepts(self.undo) {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(Reply::Done(done))
    }
}
