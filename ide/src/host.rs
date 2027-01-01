//! 正在运行的应用：一个单独的 `xhost --control` 进程，用一行一个 JSON 指挥它（coord/051）。

use std::{
    collections::{HashMap, VecDeque},
    ffi::OsString,
    path::{Path, PathBuf},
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
    folders::{self, Given, Grant, Need},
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
    /// 能运行的程序。
    #[serde(default)]
    pub programs: Vec<Grant>,
}

/// 哪个应用、数据放在哪里。
#[derive(Clone, Debug)]
pub struct Space {
    pub app: String,
    /// 存 `keep` 的目录。
    pub state: PathBuf,
    /// 试运行：文件夹用练习的，不碰用户的。
    pub trial: bool,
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
    space: Arc<Space>,
    /// 要用户放行的依赖，连同它的线。
    needs: Arc<Mutex<Vec<(String, Need)>>>,
    /// 现在放行着的。
    granted: Arc<Mutex<Vec<Grant>>>,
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
    /// 在等用户放行的线。
    waits: String,
    _group: Option<Group>,
}

impl Host {
    /// 启动，等到所有的线都织入。缺文件夹、程序的线先等着，用户给了再来。
    pub async fn start(images: &[Image], permits: Permits, space: Space) -> Result<Self, String> {
        let mut c = command("xhost");
        c.arg("--control").args(["--key-group", &group()]);
        std::fs::create_dir_all(&space.state)
            .map_err(|e| format!("建不了数据的目录 {}：{e}", space.state.display()))?;
        c.arg("--state").arg(&space.state);
        let picked = if space.trial { vec![] } else { folders::load(&space.app) };
        let granted = folders::usable(picked, &permits.programs, images);
        for g in &granted {
            let (flag, path) = match &g.what {
                Given::Folder { folder, write: true } => ("--allow-write", folder),
                Given::Folder { folder, write: false } => ("--allow-read", folder),
                Given::Program { program } => ("--allow-program", program),
            };
            let mut what = OsString::from(format!("{}.{}=", g.strand, g.key));
            what.push(path);
            c.arg(flag).arg(what);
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
                space: Arc::new(space),
                needs: Arc::new(folders::wanted(images).into()),
                granted: Arc::new(granted.into()),
            },
            child,
            events,
            listening: Vec::new(),
            faults: String::new(),
            waits: String::new(),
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
            // 在等用户放行，不是坏了。等着它的线也一样。
            Some("fault") if self.line.is_waiting() && lacks(v) => self.waits.push_str(&describe(v)),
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
                    let mut why = format!("{faults}{}", self.log(15));
                    if why.trim().is_empty() {
                        let ended = timeout(Duration::from_secs(1), self.child.wait()).await;
                        let how = ended.ok().and_then(Result::ok).map_or("不清楚怎么结束的".into(), |s| s.to_string());
                        why = format!("xhost 没有说明原因就结束了（{how}）。这不是源码的问题，再试一次");
                    }
                    return Err(format!("应用没有启动起来：\n{why}"));
                }
                Err(_) => return Err(format!("应用 30 秒还没有启动好\n{}", self.log(15))),
            }
        }
        match std::mem::take(&mut self.faults) {
            faults if faults.is_empty() => Ok(()),
            faults => Err(format!("应用没有启动起来：\n{faults}")),
        }
    }

    /// 能不能不停下来就换上这些镜像。多要了还没有给的文件夹或者程序时换不上，要重新启动，让那根线先等着。
    pub fn can_replace(&self, images: &[Image]) -> bool {
        folders::wanted(images).iter().all(|(s, n)| n.optional || self.line.granted(s, &n.key).is_some())
    }

    /// 换成新版本，状态按 `keep` 交接。
    pub async fn replace(&mut self, images: &[Image]) -> Result<(), String> {
        let paths: Vec<_> = images.iter().map(|i| &i.path).collect();
        let what = json!({"op": "replace", "images": paths});
        if let Err(why) = self.line.ask(what, Duration::from_secs(120)).await {
            // 这时已经是新版本在运行，数据宿主还会接着存。
            if !why.starts_with(NOT_SAVED) {
                return Err(why);
            }
            self.faults.push_str(&why);
        }
        *self.line.needs.lock().unwrap() = folders::wanted(images);
        let needs = self.line.needs();
        self.line.granted.lock().unwrap().retain(|g| needs.iter().any(|(s, n)| g.is_for(s, &n.key)));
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

    /// 哪些线还在等用户放行。
    pub fn waits(&self) -> &str {
        &self.waits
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
            Some(why) if v["code"] == "not_saved" => Err(format!("{NOT_SAVED}：{why}")),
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

    /// 有没有线在等用户放行文件夹或者程序。
    fn is_waiting(&self) -> bool {
        let granted = self.granted.lock().unwrap();
        let missing = |(s, n): &(String, Need)| !n.optional && !granted.iter().any(|g| g.is_for(s, &n.key));
        self.needs.lock().unwrap().iter().any(missing)
    }

    /// 要用户放行的依赖，连同它的线。
    pub fn needs(&self) -> Vec<(String, Need)> {
        self.needs.lock().unwrap().clone()
    }

    /// 界面写的名字对应哪个依赖：`photos`，几根线都有时写 `Album.photos` 或者全名。
    pub fn need(&self, name: &str) -> Result<(String, Need), String> {
        let needs = self.needs();
        let names: Vec<_> = needs.iter().map(|(s, n)| (s.clone(), n.key.clone())).collect();
        match pick_one(&names, name) {
            Ok(at) => Ok(needs[at].clone()),
            Err(true) => Err(format!("不止一根线有 {name}，写成 线名.{name}")),
            Err(false) if needs.is_empty() => {
                Err("这个软件没有要文件夹：先在线里写 `need 名字: fs.Folder@1`".into())
            }
            Err(false) => {
                let all: Vec<_> = names.iter().map(|(s, k)| format!("{s}.{k}")).collect();
                Err(format!("没有叫 {name} 的依赖要用户选，有的是 {}", all.join("、")))
            }
        }
    }

    pub fn space(&self) -> &Space {
        &self.space
    }

    pub fn granted(&self, strand: &str, key: &str) -> Option<Grant> {
        self.granted.lock().unwrap().iter().find(|g| g.is_for(strand, key)).cloned()
    }

    /// 放行一个文件夹或者程序，等它的线准备好。这个依赖原来有的换掉。
    pub async fn grant(&self, new: Grant) -> Result<(), String> {
        // `{strand, key, folder, write}` 或者 `{strand, key, program}`，正好是命令的样子。
        let mut what = json!(new);
        what["op"] = "allow".into();
        self.ask(what, Duration::from_secs(60)).await?;
        {
            let mut granted = self.granted.lock().unwrap();
            granted.retain(|g| !g.is_for(&new.strand, &new.key));
            granted.push(new);
        }
        // 等着的线来了，工具也跟着多了。
        self.tools().await.map(|_| ())
    }

    pub async fn revoke(&self, strand: &str, key: &str) -> Result<(), String> {
        let what = json!({"op": "disallow", "strand": strand, "key": key});
        self.granted.lock().unwrap().retain(|g| !g.is_for(strand, key));
        self.ask(what, Duration::from_secs(60)).await?;
        self.tools().await.map(|_| ())
    }

    /// 界面写的名字对应哪根线的哪个工具：`add`，几根线都有时写 `Ledger.add` 或者全名。
    pub fn find(&self, name: &str) -> Result<(String, String), String> {
        let tools = self.tools.lock().unwrap();
        match pick_one(&tools, name) {
            Ok(at) => Ok(tools[at].clone()),
            Err(true) => Err(format!("不止一根线有 {name}，写成 线名.{name}")),
            Err(false) if self.is_waiting() => Err(format!("{name} 现在用不了，可能要先选好文件夹")),
            Err(false) => {
                let all: Vec<_> = tools.iter().map(|(s, t)| format!("{s}.{t}")).collect();
                Err(format!("应用没有名叫 {name} 的工具，有的是 {}", all.join("、")))
            }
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
        // 到时间由宿主取消并撤销，免得死循环一直转。试运行时早些停，大模型好去改。
        let limit = if self.space().trial { 120 } else { 290 };
        let what = json!({"op": "call", "strand": strand, "tool": tool, "args": args, "limit_ms": limit * 1000});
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

/// `名字` 或者 `线名.名字` 对上的是第几个。对不上时说明是不是因为不止一个。
fn pick_one(all: &[(String, String)], name: &str) -> Result<usize, bool> {
    let fits = |(strand, own): &(String, String)| match name.rsplit_once('.') {
        None => own == name,
        Some((s, t)) => t == own && (s == strand || strand.ends_with(&format!(".{s}"))),
    };
    let mut hits = all.iter().enumerate().filter(|(_, one)| fits(one));
    match (hits.next(), hits.next()) {
        (Some((at, _)), None) => Ok(at),
        (None, _) => Err(false),
        _ => Err(true),
    }
}

/// 宿主用 `code` 说明是哪一类，不认它的文字（runtime/README.md）。换好了、但是数据没有存盘。
const NOT_SAVED: &str = "新版本已经换上，但是数据没有存好";
/// 镜像接不上以前存的数据。
pub const SAVED_DATA: &str = "存过的数据接不上";

/// 这条是说缺少依赖。
fn lacks(v: &Value) -> bool {
    v["code"] == "missing_dependency"
}

fn describe(v: &Value) -> String {
    let mut reason = v["reason"].as_str().unwrap_or_default().to_string();
    if v["code"] == "saved_data" {
        reason = format!("{SAVED_DATA}：{reason}");
    }
    match v["strand"].as_str() {
        Some(strand) => format!("{strand}：{reason}\n"),
        None => format!("{reason}\n"),
    }
}
