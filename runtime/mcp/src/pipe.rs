//! 启动一个程序，用它的标准输入输出说话：一行一条 JSON。

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    process::{Child, ChildStderr, ChildStdin, Command, ExitStatus},
    sync::{
        mpsc::{channel, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{
    lock,
    process::{self, Tree},
    wire::{self, Fault, Inbox, MAX},
    ReapStatus, ReapTicket,
};

/// 关掉输入以后，等它自己退出这么久，还不退出就结束它。
const GRACE: Duration = Duration::from_secs(2);
/// stdout 可能受继承的句柄牵制，整个清理观测必须有上限。
const REAP_LIMIT: Duration = Duration::from_secs(10);
/// 出错时给用户看它最后写到标准错误的这么多字节。
const TAIL: usize = 2000;

pub struct Pipe(Arc<Shared>, Mutex<Option<Workers>>, ReapTicket);

struct Settled {
    status: ExitStatus,
    tree: Tree,
    errors: JoinHandle<()>,
}

struct Workers {
    reader: JoinHandle<Option<Settled>>,
    writer: JoinHandle<()>,
}

struct Shared {
    /// 要写给程序的内容。拿掉它，程序的输入就关上了。
    lines: Mutex<Option<Sender<Vec<u8>>>>,
    state: Mutex<State>,
    tree: Mutex<Option<Tree>>,
    /// 程序写到标准错误的最后一段。
    tail: Mutex<Vec<u8>>,
}

#[derive(Default)]
struct State {
    waiting: HashMap<u64, Sender<Value>>,
    /// 不能再用了，以及为什么。
    ended: Option<String>,
}

impl Shared {
    fn tell(&self, message: &Value) {
        if let Some(lines) = &*lock(&self.lines) {
            let mut line = message.to_string().into_bytes();
            line.push(b'\n');
            let _ = lines.send(line);
        }
    }

    fn end(&self, why: String) {
        let mut state = lock(&self.state);
        state.ended.get_or_insert(why);
        // 丢掉发送端，等着的调用马上得到“断开了”。
        state.waiting.clear();
    }
}

impl Pipe {
    pub fn start(name: &str, mut command: Command, inbox: Inbox) -> Result<Self, String> {
        let (lines, queue) = channel::<Vec<u8>>();
        let shared = Arc::new(Shared {
            lines: Mutex::new(Some(lines)),
            state: Mutex::default(),
            tree: Mutex::new(None),
            tail: Mutex::default(),
        });
        let (started, wait) = channel();
        let keep = shared.clone();
        // 启动程序、读它的输出、最后回收它，都在这一个线程里。
        let reader = thread::spawn(move || {
            let child = match launch(&mut command, &keep) {
                Ok(child) => child,
                Err(e) => {
                    let _ = started.send(Err(e));
                    return None;
                }
            };
            keep.look_after(child, started, inbox)
        });
        let mut stdin = wait
            .recv()
            .map_err(|_| "failed while starting".to_string())?
            .map_err(|e| process::failed(name, &e))?;
        // 对方不读的时候写会一直卡住，所以单独用一个线程写。
        let writer = thread::spawn(move || {
            while let Ok(line) = queue.recv() {
                if stdin.write_all(&line).and_then(|()| stdin.flush()).is_err() {
                    break;
                }
            }
        });
        Ok(Self(
            shared,
            Mutex::new(Some(Workers { reader, writer })),
            ReapTicket::new(ReapStatus::Pending),
        ))
    }

    pub fn tell(&self, message: &Value) {
        self.0.tell(message);
    }

    pub fn ask(&self, id: u64, message: &Value, until: Instant) -> Result<Value, Fault> {
        self.ask_guarded(id, message, until, || Ok(()))
    }

    pub fn ask_guarded(
        &self,
        id: u64,
        message: &Value,
        until: Instant,
        guard: impl FnOnce() -> Result<(), Fault>,
    ) -> Result<Value, Fault> {
        let (give, take) = channel();
        {
            let mut state = lock(&self.0.state);
            if let Some(why) = &state.ended {
                return Err(Fault::Broken(why.clone()));
            }
            state.waiting.insert(id, give);
        }
        let mut line = message.to_string().into_bytes();
        line.push(b'\n');
        if let Err(e) = guard() {
            lock(&self.0.state).waiting.remove(&id);
            return Err(e);
        }
        if let Some(lines) = &*lock(&self.0.lines) {
            let _ = lines.send(line);
        }
        match take.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(reply) => Ok(reply),
            Err(RecvTimeoutError::Timeout) => {
                lock(&self.0.state).waiting.remove(&id);
                Err(Fault::Late)
            }
            Err(RecvTimeoutError::Disconnected) => {
                let why = lock(&self.0.state).ended.clone();
                Err(Fault::Broken(why.unwrap_or_else(|| "disconnected".into())))
            }
        }
    }

    pub fn is_running(&self) -> bool {
        lock(&self.0.state).ended.is_none()
    }

    /// 它最后说了什么。等太久时一起告诉用户。
    pub fn last_words(&self) -> String {
        self.0.last_words()
    }

    pub fn close(&self) {
        // 写的线程随着发送端结束，程序的输入就关上了。
        lock(&self.0.lines).take();
        self.0.end("already stopped".into());
        // 只有首个关闭者拿到 JoinHandle，重复 stop、abort 和 Drop 共享一个结果。
        let Some(workers) = lock(&self.1).take() else {
            return;
        };
        let shared = self.0.clone();
        let ticket = self.ticket();
        if thread::Builder::new()
            .spawn(move || {
                let status = workers
                    .finish(&shared)
                    .map_or(ReapStatus::Uncertain, ReapStatus::Reaped);
                ticket.finish(status);
            })
            .is_err()
        {
            // 清理线程无法启动，仍请求结束，但不能证明线程均已退出。
            if let Some(tree) = &*lock(&self.0.tree) {
                tree.kill()
            }
            self.2.finish(ReapStatus::Uncertain);
        }
    }

    pub fn ticket(&self) -> ReapTicket {
        self.2.clone()
    }
}

impl Workers {
    fn finish(self, shared: &Shared) -> Option<ExitStatus> {
        let start = Instant::now();
        let mut killed = false;
        // stdout 可能仍被阻塞的子进程持有，不能先无期限 join。
        while !self.reader.is_finished() {
            if !killed && start.elapsed() >= GRACE {
                if let Some(tree) = &*lock(&shared.tree) {
                    tree.kill()
                }
                killed = true;
            }
            if start.elapsed() >= REAP_LIMIT {
                return None;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let Settled {
            status,
            tree,
            errors,
        } = self.reader.join().ok()??;
        while !self.writer.is_finished() || !errors.is_finished() || !tree.empty().ok()? {
            if start.elapsed() >= REAP_LIMIT {
                return None;
            }
            thread::sleep(Duration::from_millis(10));
        }
        self.writer.join().ok()?;
        errors.join().ok()?;
        Some(status)
    }
}

fn launch(command: &mut Command, shared: &Shared) -> std::io::Result<Child> {
    Tree::prepare(command);
    let mut child = command.spawn()?;
    match Tree::adopt(&child) {
        Ok(tree) => *lock(&shared.tree) = Some(tree),
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    }
    Ok(child)
}

type Started = Sender<std::io::Result<ChildStdin>>;

impl Shared {
    fn look_after(
        self: Arc<Self>,
        mut child: Child,
        started: Started,
        inbox: Inbox,
    ) -> Option<Settled> {
        let (stdin, stdout, stderr) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (Some(stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
            return None;
        };
        let _ = started.send(Ok(stdin));
        drop(started);
        let (closed, errors) = channel::<()>();
        let keep = self.clone();
        let stderr_thread = thread::spawn(move || {
            let _closed = closed;
            keep.listen_to_errors(stderr);
        });

        let mut out = BufReader::new(stdout);
        let mut bytes = Vec::new();
        let mut why = None;
        loop {
            bytes.clear();
            match out
                .by_ref()
                .take(MAX as u64 + 1)
                .read_until(b'\n', &mut bytes)
            {
                Ok(0) | Err(_) => break,
                Ok(n) if n > MAX => {
                    why = Some("it sent too much at once".to_string());
                    break;
                }
                Ok(_) => {}
            }
            // 有的程序会往标准输出写提示，读不懂的行不管它。
            if let Ok(message) = serde_json::from_slice::<Value>(&bytes) {
                self.receive(message, &inbox);
            }
        }
        lock(&self.lines).take();
        drop(out);
        let settled = self.wait(&mut child, why.is_some());
        // 它写的错误可能还在路上，稍等一下。
        let _ = errors.recv_timeout(Duration::from_millis(300));
        let why = why.unwrap_or_else(|| match &settled {
            Some((status, _)) => match status.code() {
                Some(code) => format!("its program exited with code {code}{}", self.last_words()),
                None => format!("its program was terminated{}", self.last_words()),
            },
            None => format!(
                "could not confirm that its program exited{}",
                self.last_words()
            ),
        });
        self.end(why);
        settled.map(|(status, tree)| Settled {
            status,
            tree,
            errors: stderr_thread,
        })
    }

    fn receive(&self, message: Value, inbox: &Inbox) {
        for message in wire::each(message) {
            if let Some(answer) = wire::answer(&message) {
                self.tell(&answer);
            } else if message.get("method").is_some() {
                inbox.hear(&message);
            } else if let Some(id) = wire::id(&message) {
                if let Some(give) = lock(&self.state).waiting.remove(&id) {
                    let _ = give.send(message);
                }
            }
        }
    }

    /// 输出关上以后，等程序退出，不退出就结束它。
    fn wait(&self, child: &mut Child, now: bool) -> Option<(ExitStatus, Tree)> {
        let start = Instant::now();
        let mut killed = false;
        loop {
            // 回收和取走 Tree 持同一把锁，避免后台线程在组长已回收后误杀复用的组号。
            let mut tree = lock(&self.tree);
            let t = tree.as_ref()?;
            match t.settle(child) {
                Ok(Some(status)) => return Some((status, tree.take()?)),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => {
                    tree.take();
                    return None;
                }
                Ok(None) if !killed && (now || start.elapsed() >= GRACE) => {
                    t.kill();
                    killed = true;
                }
                Ok(None) => {}
            }
            if start.elapsed() >= 3 * GRACE {
                tree.take();
                return None;
            }
            drop(tree);
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn listen_to_errors(&self, mut from: ChildStderr) {
        let mut some = [0; 4096];
        while let Ok(n @ 1..) = from.read(&mut some) {
            let mut tail = lock(&self.tail);
            tail.extend_from_slice(&some[..n]);
            let extra = tail.len().saturating_sub(TAIL);
            tail.drain(..extra);
        }
    }

    fn last_words(&self) -> String {
        let tail = lock(&self.tail);
        // 截断可能落在一个字的中间。
        let start = tail.iter().position(|b| b & 0xC0 != 0x80).unwrap_or(0);
        let text = process::text(&tail[start..]);
        match text.trim() {
            "" => String::new(),
            text => format!("; its last output was:\n{text}"),
        }
    }
}
