//! 正在运行的应用：一个单独的 `xhost --control` 进程，用一行一个 JSON 指挥它（coord/051）。

use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    process::Stdio,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use serde::{Deserialize, Serialize};

use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin},
    sync::{mpsc, oneshot},
    time::{timeout, timeout_at, Instant},
};

use crate::{
    apps::Image,
    process::{command, start_failed, Group},
    settings::group,
};

/// 启动时放行什么。变了就要重新启动。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Permits {
    pub net: Vec<String>,
    /// 线的全名，key 的名字。
    pub keys: Vec<(String, String)>,
    pub listen: Vec<String>,
    /// 一直运行的工具：线的全名，工具名。
    pub background: Vec<(String, String)>,
}

type Waiting = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Value>>>>>;

/// 给宿主发命令的线路。界面和智能体各拿一份，可以同时用。
#[derive(Clone)]
pub struct Line {
    stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
    waiting: Waiting,
    next: Arc<AtomicU64>,
    log: Log,
    /// 线的全名和它的工具名。换了新版本要重新问。
    tools: Arc<Mutex<Vec<(String, String)>>>,
}

type Log = Arc<Mutex<VecDeque<String>>>;

pub struct Host {
    pub permits: Permits,
    pub line: Line,
    child: Child,
    events: mpsc::UnboundedReceiver<Value>,
    /// 正在监听的地址。
    pub listening: Vec<String>,
    /// 还没有告诉大模型的问题。
    faults: String,
    _group: Option<Group>,
}

impl Host {
    /// 启动，等到所有的线都织入。`state` 是存 `keep` 的目录，没有就不存。
    pub async fn start(
        images: &[Image],
        permits: Permits,
        state: Option<&Path>,
    ) -> Result<Self, String> {
        let mut c = command("xhost");
        c.arg("--control").args(["--key-group", &group()]);
        if let Some(state) = state {
            std::fs::create_dir_all(state)
                .map_err(|e| format!("建不了数据的目录 {}：{e}", state.display()))?;
            c.arg("--state").arg(state);
        }
        for net in &permits.net {
            c.args(["--allow-net", net]);
        }
        for (strand, key) in &permits.keys {
            c.args(["--allow-key", &format!("{strand}={key}")]);
        }
        c.args(images.iter().map(|i| &i.path));
        for (strand, tool) in &permits.background {
            let at = images
                .iter()
                .position(|i| i.strand == *strand)
                .ok_or_else(|| format!("没有名叫 {strand} 的线"))?;
            c.args(["--keep-tool", &format!("{}.{tool}", at + 1)]);
        }
        c.arg("--serve");
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| start_failed("xhost", e))?;
        let group = Group::of(&child);
        let stdin = child.stdin.take().expect("接了管道");
        let stdout = child.stdout.take().expect("接了管道");
        let stderr = child.stderr.take().expect("接了管道");
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let (to, events) = mpsc::unbounded_channel();
        let answers = waiting.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                match v["id"].as_u64() {
                    Some(id) => {
                        let slot = answers.lock().unwrap().as_mut().and_then(|w| w.remove(&id));
                        if let Some(slot) = slot {
                            let _ = slot.send(v);
                        }
                    }
                    None => {
                        let _ = to.send(v);
                    }
                }
            }
            // 进程结束了：还在等回答的都不用再等。
            answers.lock().unwrap().take();
        });
        let log = Log::default();
        let tail = log.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut tail = tail.lock().unwrap();
                tail.push_back(line);
                if tail.len() > 200 {
                    tail.pop_front();
                }
            }
        });
        let mut host = Self {
            permits,
            line: Line {
                stdin: Arc::new(stdin.into()),
                waiting,
                next: Arc::new(1.into()),
                log,
                tools: Arc::default(),
            },
            child,
            events,
            listening: Vec::new(),
            faults: String::new(),
            _group: group,
        };
        host.ready().await?;
        host.listen().await;
        host.line.tools().await?;
        Ok(host)
    }

    /// 等网页的端口都打开。打不开的会有一条说明，例如端口被占用。
    async fn listen(&mut self) {
        let end = Instant::now() + Duration::from_secs(10);
        while self.listening.len() < self.permits.listen.len() && self.faults.is_empty() {
            match timeout_at(end, self.events.recv()).await {
                Ok(Some(v)) => self.see(&v),
                _ => return,
            }
        }
    }

    fn see(&mut self, v: &Value) {
        match v["event"].as_str() {
            Some("fault") => self.faults.push_str(&describe(v)),
            Some("listening") => {
                let address = v["address"].as_str().unwrap_or_default().to_string();
                if !self.listening.contains(&address) {
                    self.listening.push(address);
                }
            }
            _ => {}
        }
    }

    /// 等到每根线都激活了，或者确定起不来。端口打开的消息可能在它前面，也可能在后面。
    async fn ready(&mut self) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            match timeout_at(end, self.events.recv()).await {
                Ok(Some(v)) if v["event"] == "ready" => break,
                Ok(Some(v)) => self.see(&v),
                Ok(None) => {
                    let faults = std::mem::take(&mut self.faults);
                    return Err(format!("应用没有启动起来：\n{faults}{}", self.log(15)));
                }
                Err(_) => return Err(format!("应用 30 秒还没有启动好\n{}", self.log(15))),
            }
        }
        match std::mem::take(&mut self.faults) {
            faults if faults.is_empty() => Ok(()),
            faults => Err(format!("应用没有启动起来：\n{faults}")),
        }
    }

    /// 换成新版本，状态按 `keep` 交接。
    pub async fn replace(&mut self, images: &[Image]) -> Result<(), String> {
        let paths: Vec<_> = images.iter().map(|i| &i.path).collect();
        let what = json!({"op": "replace", "images": paths});
        if let Err(why) = self.line.ask(what, Duration::from_secs(120)).await {
            // 这时已经是新版本在运行，数据宿主还会接着存。
            if !why.starts_with("新版本已经换上") {
                return Err(why);
            }
            self.faults.push_str(&why);
        }
        self.line.tools().await?;
        Ok(())
    }

    /// 停掉。说一声让它自己收拾，不肯停再结束它。
    pub async fn stop(mut self) {
        let _ = self.line.ask(json!({"op": "stop"}), Duration::from_secs(10)).await;
        if timeout(Duration::from_secs(3), self.child.wait()).await.is_err() {
            let _ = self.child.kill().await;
        }
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// 上次看过以后又出了什么事。
    pub fn news(&mut self) -> String {
        while let Ok(v) = self.events.try_recv() {
            self.see(&v);
        }
        std::mem::take(&mut self.faults)
    }

    /// 应用最近写的日志。
    pub fn log(&self, lines: usize) -> String {
        self.line.log(lines)
    }
}

impl Line {
    /// 宿主还在不在。
    pub fn is_open(&self) -> bool {
        self.waiting.lock().unwrap().is_some()
    }

    /// 发一条命令，等它回答。
    async fn ask(&self, mut what: Value, limit: Duration) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        what["id"] = id.into();
        let (to, answer) = oneshot::channel();
        let gone = || "应用已经停了".to_string();
        self.waiting.lock().unwrap().as_mut().ok_or_else(gone)?.insert(id, to);
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(format!("{what}\n").as_bytes()).await.map_err(|_| gone())?;
        stdin.flush().await.map_err(|_| gone())?;
        drop(stdin);
        let v = match timeout(limit, answer).await {
            Ok(v) => v.map_err(|_| format!("应用停了：\n{}", self.log(15)))?,
            Err(_) => return Err(format!("等了 {} 秒，还没有结果", limit.as_secs())),
        };
        match v["error"].as_str() {
            Some(why) => Err(why.to_string()),
            None => Ok(v),
        }
    }

    /// 有哪些工具，连同参数和返回值的说明。
    pub async fn tools(&self) -> Result<Value, String> {
        let all = self.ask(json!({"op": "tools"}), Duration::from_secs(20)).await?["ok"].take();
        let mut names = Vec::new();
        for strand in all["strands"].as_array().into_iter().flatten() {
            for tool in strand["tools"].as_array().into_iter().flatten() {
                if let (Some(s), Some(t)) = (strand["strand"].as_str(), tool["name"].as_str()) {
                    names.push((s.to_string(), t.to_string()));
                }
            }
        }
        *self.tools.lock().unwrap() = names;
        Ok(all)
    }

    /// 界面写的名字对应哪根线的哪个工具：`add`，几根线都有时写 `Ledger.add` 或者全名。
    pub fn find(&self, name: &str) -> Result<(String, String), String> {
        let tools = self.tools.lock().unwrap();
        let fits = |(strand, tool): &&(String, String)| match name.rsplit_once('.') {
            None => tool == name,
            Some((s, t)) => t == tool && (s == strand || strand.ends_with(&format!(".{s}"))),
        };
        let mut hits = tools.iter().filter(fits);
        match (hits.next(), hits.next()) {
            (Some(one), None) => Ok(one.clone()),
            (None, _) => {
                let all: Vec<_> = tools.iter().map(|(s, t)| format!("{s}.{t}")).collect();
                Err(format!("应用没有名叫 {name} 的工具，有的是 {}", all.join("、")))
            }
            _ => Err(format!("不止一根线有 {name}，写成 线名.{name}")),
        }
    }

    /// 把现在的数据另存一份完整的到 `to`，那里要是空的。
    pub async fn save_to(&self, to: &Path) -> Result<(), String> {
        let what = json!({"op": "save", "to": to});
        self.ask(what, Duration::from_secs(60)).await.map(|_| ())
    }

    /// 调用一个工具。返回草稿号时，要用户同意以后才真正执行。
    pub async fn call(
        &self,
        strand: &str,
        tool: &str,
        args: Value,
    ) -> Result<(Option<u64>, Value), String> {
        let what = json!({"op": "call", "strand": strand, "tool": tool, "args": args});
        let mut v = self.ask(what, Duration::from_secs(300)).await?;
        Ok((v["draft"].as_u64(), v["ok"].take()))
    }

    pub async fn decide(&self, draft: u64, yes: bool) -> Result<Value, String> {
        let op = if yes { "approve" } else { "discard" };
        let what = json!({"op": op, "draft": draft});
        Ok(self.ask(what, Duration::from_secs(300)).await?["ok"].take())
    }

    /// 应用最近写的日志。
    pub fn log(&self, lines: usize) -> String {
        let log = self.log.lock().unwrap();
        let skip = log.len().saturating_sub(lines);
        log.iter().skip(skip).map(|l| format!("{l}\n")).collect()
    }
}

fn describe(v: &Value) -> String {
    let reason = v["reason"].as_str().unwrap_or_default();
    match v["strand"].as_str() {
        Some(strand) => format!("{strand}：{reason}\n"),
        None => format!("{reason}\n"),
    }
}
