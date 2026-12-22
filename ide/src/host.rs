//! 正在运行的应用：一个单独的 `xhost --control` 进程，用一行一个 JSON 指挥它（coord/051）。

use std::{
    collections::{HashMap, VecDeque},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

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
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Permits {
    pub net: Vec<String>,
    /// 线的全名，key 的名字。
    pub keys: Vec<(String, String)>,
    pub listen: Vec<String>,
    /// 一直运行的工具：线的全名，工具名。
    pub background: Vec<(String, String)>,
}

type Waiting = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Value>>>>>;

pub struct Host {
    pub permits: Permits,
    stdin: ChildStdin,
    child: Child,
    waiting: Waiting,
    next: u64,
    events: mpsc::UnboundedReceiver<Value>,
    /// 正在监听的地址。
    pub listening: Vec<String>,
    /// 还没有告诉大模型的问题。
    faults: String,
    log: Arc<Mutex<VecDeque<String>>>,
    _group: Option<Group>,
}

impl Host {
    /// 启动，等到所有的线都织入。
    pub async fn start(images: &[Image], permits: Permits) -> Result<Self, String> {
        let mut c = command("xhost");
        c.arg("--control").args(["--key-group", &group()]);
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
        let log = Arc::<Mutex<VecDeque<String>>>::default();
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
            stdin,
            child,
            waiting,
            next: 1,
            events,
            listening: Vec::new(),
            faults: String::new(),
            log,
            _group: group,
        };
        host.ready().await?;
        host.listen().await;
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

    /// 发一条命令，等它回答。
    async fn ask(&mut self, mut what: Value, limit: Duration) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        what["id"] = id.into();
        let (to, answer) = oneshot::channel();
        let gone = || "应用已经停了".to_string();
        self.waiting.lock().unwrap().as_mut().ok_or_else(gone)?.insert(id, to);
        self.stdin.write_all(format!("{what}\n").as_bytes()).await.map_err(|_| gone())?;
        self.stdin.flush().await.map_err(|_| gone())?;
        let v = match timeout(limit, answer).await {
            Ok(v) => v.map_err(|_| format!("应用停了：\n{}", self.log(15)))?,
            Err(_) => return Err(format!("等了 {} 秒，还没有结果", limit.as_secs())),
        };
        match v["error"].as_str() {
            Some(why) => Err(why.to_string()),
            None => Ok(v),
        }
    }

    pub async fn tools(&mut self) -> Result<Value, String> {
        Ok(self.ask(json!({"op": "tools"}), Duration::from_secs(20)).await?["ok"].take())
    }

    /// 调用一个工具。返回草稿号时，要用户同意以后才真正执行。
    pub async fn call(
        &mut self,
        strand: &str,
        tool: &str,
        args: Value,
    ) -> Result<(Option<u64>, Value), String> {
        let what = json!({"op": "call", "strand": strand, "tool": tool, "args": args});
        let mut v = self.ask(what, Duration::from_secs(300)).await?;
        Ok((v["draft"].as_u64(), v["ok"].take()))
    }

    pub async fn decide(&mut self, draft: u64, yes: bool) -> Result<Value, String> {
        let op = if yes { "approve" } else { "discard" };
        let what = json!({"op": op, "draft": draft});
        Ok(self.ask(what, Duration::from_secs(300)).await?["ok"].take())
    }

    /// 换成新版本，状态按 `keep` 交接。
    pub async fn replace(&mut self, images: &[Image]) -> Result<(), String> {
        let paths: Vec<_> = images.iter().map(|i| &i.path).collect();
        self.ask(json!({"op": "replace", "images": paths}), Duration::from_secs(120)).await?;
        Ok(())
    }

    /// 停掉。说一声让它自己收拾，不肯停再结束它。
    pub async fn stop(mut self) {
        let _ = self.ask(json!({"op": "stop"}), Duration::from_secs(10)).await;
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
