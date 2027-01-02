//! `xhost --control`：长期运行，标准输入一行一个 JSON 命令，标准输出一行一个 JSON 回答或事件。
//! 每个命令在自己的线程上做，谁先做完谁先回答。主线程推进编排、报告事件，收到 stop 就拆出全部的线。
use serde_json::{json, value::RawValue, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use x_agent::{Draft, Notice, Resident, Response, Tools};
use x_runtime::{Allow, Approval, DownCode, Event, Health, Place, Runtime, State, StrandId};

/// 主线程隔多久看一次事件和要不要停。
pub(crate) const TICK: Duration = Duration::from_millis(50);
/// 命令行没有写 `--wait-ms` 时，命令最多等线激活这么久。
pub(crate) const WAIT: Duration = Duration::from_secs(10);

/// 织入体、条件块一直在计算时，等它这么久就先去做别的。
pub(crate) const PATIENCE: Duration = Duration::from_millis(50);

/// 停下时最多等这么久。撤销里的死循环、没完没了的递归取消不了，只能连同进程一起结束。
pub(crate) const STOP: Duration = Duration::from_secs(5);

/// 要一直运行的常驻工具：第几个镜像、工具名、参数。
pub type Keep = (usize, String, String);

pub struct Options {
    pub images: Vec<PathBuf>,
    pub keeps: Vec<Keep>,
    /// 写了 `--serve`，值是 `--listen` 的覆盖项。
    pub serve: Option<BTreeMap<String, String>>,
    pub wait: Option<Duration>,
    pub draft_ttl: Option<Duration>,
    pub saves: bool,
}

/// 标准输出，以及等人答复的替换请求。
#[derive(Default)]
pub struct Console {
    out: Mutex<()>,
    approvals: Mutex<BTreeMap<u64, Approval>>,
    stopping: AtomicBool,
    /// `stop` 的 id，标准输入关闭引起的停下没有。
    stop: Mutex<Option<String>>,
}

impl Console {
    /// 写一行，马上送出。对方已经不读了就停下。
    fn line(&self, text: &str) {
        let _turn = self.out.lock().unwrap();
        let mut out = io::stdout().lock();
        if writeln!(out, "{text}").and_then(|_| out.flush()).is_err() {
            self.stopping.store(true, SeqCst);
        }
    }
    fn event(&self, event: Value) {
        self.line(&event.to_string())
    }
    fn fault(&self, strand: Option<&str>, reason: &str) {
        self.broke(strand, reason, None, None)
    }
    fn broke(
        &self,
        strand: Option<&str>,
        reason: &str,
        code: Option<&'static str>,
        at: Option<Place>,
    ) {
        let mut event = json!({"event": "fault", "strand": strand, "reason": reason});
        if let Some(code) = code {
            event["code"] = code.into()
        }
        if let Some(at) = at {
            event["at"] = json!({"file": at.file, "line": at.line})
        }
        self.event(event)
    }
    fn error(&self, id: &str, reason: &str) {
        self.failed(id, &reason.into())
    }
    fn failed(&self, id: &str, e: &Failure) {
        let reason = Value::from(e.reason.as_str());
        let at = e.at.as_ref().map_or(String::new(), |at| {
            format!(",\"at\":{}", json!({"file": at.file, "line": at.line}))
        });
        let code = e
            .code
            .map_or(String::new(), |c| format!(",\"code\":\"{c}\""));
        self.line(&format!("{{\"id\":{id},\"error\":{reason}{code}{at}}}"))
    }
    /// 回答 `stop`。
    fn stopped(&self, failure: Option<&str>) {
        if let Some(id) = self.stop.lock().unwrap().take() {
            match failure {
                Some(e) => self.error(&id, e),
                None => self.line(&format!("{{\"id\":{id},\"ok\":null}}")),
            }
        }
    }
    fn stopping(&self) -> bool {
        self.stopping.load(SeqCst)
    }
    /// 替换、插入别的线的请求要更多权限，等 `answer`。
    pub fn ask(&self, approval: Approval) {
        let upgrade = approval.upgrade();
        let members = upgrade.members.iter();
        let members = members.map(|m| json!({"strand": m.name, "adds": m.added}));
        let inserted = upgrade.inserted.iter();
        let inserted = inserted.map(|i| json!({"strand": i.name, "adds": i.added, "insert": true}));
        let event = json!({
            "event": "approval",
            "request": upgrade.request,
            "by": upgrade.name,
            "strands": members.chain(inserted).collect::<Vec<_>>(),
        });
        self.approvals
            .lock()
            .unwrap()
            .insert(upgrade.request, approval);
        self.event(event);
    }
}

/// 命令里的字段。参数保留原文，不经过浮点数转换。
struct Request {
    id: String,
    op: String,
    fields: BTreeMap<String, Box<RawValue>>,
}

impl Request {
    /// 出错时连同能认出来的 id 一起返回。
    fn parse(line: &[u8]) -> Result<Self, (String, String)> {
        let nobody = |e: String| ("null".to_owned(), e);
        let line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
        let mut fields: BTreeMap<String, Box<RawValue>> =
            serde_json::from_slice(line).map_err(|e| {
                nobody(format!(
                    "a command must be one JSON object on one line: {e}"
                ))
            })?;
        let id = fields.remove("id").map(|id| id.get().to_owned());
        let id = id
            .filter(|id| id.starts_with(|c: char| c == '"' || c == '-' || c.is_ascii_digit()))
            .ok_or_else(|| nobody("a command needs an `id`, a number or a string".into()))?;
        match fields.remove("op").map(|op| serde_json::from_str(op.get())) {
            Some(Ok(op)) => Ok(Self { id, op, fields }),
            _ => Err((id, "a command needs an `op`, a string".into())),
        }
    }
    fn raw(&mut self, name: &str) -> Option<Box<RawValue>> {
        self.fields.remove(name)
    }
    fn take<T: serde::de::DeserializeOwned>(
        &mut self,
        name: &str,
        what: &str,
    ) -> Result<T, String> {
        let raw = self
            .raw(name)
            .ok_or_else(|| format!("{} needs `{name}`", self.op))?;
        serde_json::from_str(raw.get())
            .map_err(|_| format!("for {}, `{name}` must be {what}", self.op))
    }
    /// 不写就是 false。
    fn flag(&mut self, name: &str) -> Result<bool, String> {
        match self.fields.contains_key(name) {
            true => self.take(name, "true or false"),
            false => Ok(false),
        }
    }
    /// 取完要用的字段以后调用，写错名字的字段不能悄悄忽略。
    fn done(&self) -> Result<(), String> {
        match self.fields.keys().next() {
            Some(name) => Err(format!("{} has no field `{name}`", self.op)),
            None => Ok(()),
        }
    }
}

/// 命令没有做成的原因。工具断线时另有位置。
struct Failure {
    reason: String,
    /// 给程序看的种类。要区别对待的才有。
    code: Option<&'static str>,
    at: Option<Place>,
}
impl<T: Into<String>> From<T> for Failure {
    fn from(reason: T) -> Self {
        let reason = reason.into();
        Self {
            reason,
            code: None,
            at: None,
        }
    }
}

struct Host<'r> {
    rt: &'r Arc<Runtime>,
    console: &'r Arc<Console>,
    wait: Duration,
    draft_ttl: Option<Duration>,
    /// 线的全名和它用过的某一个编号。
    names: Mutex<BTreeMap<String, StrandId>>,
    bound: Mutex<HashMap<StrandId, Arc<Tools<'r>>>>,
    drafts: Mutex<BTreeMap<u64, Draft<'r>>>,
    /// 一次只做一个 `replace`。
    replacing: Mutex<()>,
    /// 换过几次版本，主线程据此重新看要不要监听。
    replaced: AtomicU64,
    /// 写了 `--state`。
    saves: bool,
}

impl<'r> Host<'r> {
    fn handle(&self, mut req: Request) {
        match self.answer(&mut req) {
            Ok(rest) => self.console.line(&format!("{{\"id\":{},{rest}}}", req.id)),
            Err(e) => self.console.failed(&req.id, &e),
        }
    }
    /// 返回 id 后面的字段。
    fn answer(&self, req: &mut Request) -> Result<String, Failure> {
        let ok = |v: &Value| format!("\"ok\":{v}");
        match req.op.as_str() {
            "tools" => {
                req.done()?;
                Ok(ok(&self.tools()))
            }
            "call" => {
                let strand: String = req.take("strand", "the full name of a strand")?;
                let tool: String = req.take("tool", "a tool name")?;
                let args = req.raw("args");
                let limit = match req.fields.contains_key("limit_ms") {
                    true => {
                        let ms: std::num::NonZeroU64 =
                            req.take("limit_ms", "a positive number of milliseconds")?;
                        Some(Duration::from_millis(ms.get()))
                    }
                    false => None,
                };
                req.done()?;
                let args = args.as_ref().map_or("{}", |a| a.get());
                match self.call(&strand, &tool, args, limit)? {
                    Response::Value(v) => Ok(ok(&v)),
                    Response::Draft(draft) => {
                        let (id, text) = (draft.id(), ok(draft.value()));
                        let mut drafts = self.drafts.lock().unwrap();
                        drafts.retain(|_, d| d.valid());
                        drafts.insert(id, draft);
                        Ok(format!("\"draft\":{id},{text}"))
                    }
                }
            }
            "approve" | "discard" => {
                let id: u64 = req.take("draft", "a draft number")?;
                req.done()?;
                let draft = self.drafts.lock().unwrap().remove(&id);
                let draft = draft.ok_or_else(|| {
                    format!("draft {id} does not exist, was already handled, or is no longer valid because the strand stopped or was replaced or the draft expired")
                })?;
                if req.op == "approve" {
                    draft.permit()?.commit()?;
                } else {
                    draft.discard();
                }
                Ok(ok(&Value::Null))
            }
            "answer" => {
                let id: u64 = req.take("request", "a request number")?;
                let allow: bool = req.take("allow", "true or false")?;
                req.done()?;
                let approval = self.console.approvals.lock().unwrap().remove(&id);
                let approval = approval
                    .ok_or_else(|| format!("no replace request {id} is waiting for an answer"))?;
                let waiting = if allow {
                    approval.approve()
                } else {
                    approval.reject()
                };
                match waiting {
                    true => Ok(ok(&Value::Null)),
                    false => Err("the strand that made the request is no longer waiting".into()),
                }
            }
            "save" => {
                let to: Option<PathBuf> = match req.fields.contains_key("to") {
                    true => Some(req.take("to", "a directory")?),
                    false => None,
                };
                req.done()?;
                // 正在换的线等换完再存。
                let _turn = self.replacing.lock().unwrap();
                match to {
                    Some(dir) => self.rt.save_copy(&dir, self.wait)?,
                    None => self.rt.save(self.wait)?,
                }
                Ok(ok(&Value::Null))
            }
            "replace" => {
                let images: Vec<PathBuf> = req.take("images", "an array of image paths")?;
                req.done()?;
                self.replace(&images)?;
                Ok(ok(&Value::Null))
            }
            "allow" if req.fields.contains_key("insert") => {
                let strand: String = req.take("strand", "the full name of a strand")?;
                let dir: PathBuf = req.take("insert", "an image directory")?;
                let early = req.flag("early")?;
                req.done()?;
                if !early && self.id(&strand).is_none() {
                    return Err(format!("there is no strand {strand}").into());
                }
                self.rt.allow_insert(&strand, &dir)?;
                Ok(ok(&Value::Null))
            }
            "disallow" if req.fields.contains_key("insert") => {
                let strand: String = req.take("strand", "the full name of a strand")?;
                let dir: PathBuf = req.take("insert", "an image directory")?;
                req.done()?;
                self.rt.disallow_insert(&strand, Some(&dir));
                Ok(ok(&Value::Null))
            }
            "allow" => {
                let (strand, key) = self.dependency(req)?;
                let allow = if req.fields.contains_key("program") {
                    Allow::Tool(req.take("program", "the path of a program")?)
                } else {
                    if !req.fields.contains_key("folder") {
                        return Err("`allow` needs `folder`, `program` or `insert`".into());
                    }
                    Allow::Place {
                        dir: req.take("folder", "the path of a folder")?,
                        can_write: req.flag("write")?,
                    }
                };
                let early = req.flag("early")?;
                req.done()?;
                let _turn = self.replacing.lock().unwrap();
                self.settle(&strand);
                self.rt.allow(&strand, &key, allow, early, self.wait)?;
                self.settle(&strand);
                Ok(ok(&Value::Null))
            }
            "disallow" => {
                let (strand, key) = self.dependency(req)?;
                req.done()?;
                let _turn = self.replacing.lock().unwrap();
                self.rt.disallow(&strand, &key, self.wait)?;
                self.settle(&strand);
                Ok(ok(&Value::Null))
            }
            op => Err(format!("there is no command `{op}`").into()),
        }
    }

    fn dependency(&self, req: &mut Request) -> Result<(String, String), String> {
        Ok((
            req.take("strand", "the full name of a strand")?,
            req.take("key", "a dependency name")?,
        ))
    }
    /// 依赖来去以后等线安定下来。它一直忙着也不算错。
    fn settle(&self, strand: &str) {
        if let Some(id) = self.id(strand) {
            let done = |rt: &Runtime| self.console.stopping() || rt.settled(id);
            self.rt.run_until(self.wait, done);
        }
    }
    fn id(&self, strand: &str) -> Option<StrandId> {
        self.strands().get(strand).copied()
    }
    /// 现在的各根线，包括由别的线插入的。
    fn strands(&self) -> BTreeMap<String, StrandId> {
        let mut all = self.names.lock().unwrap().clone();
        all.extend(self.rt.inserted());
        all
    }
    /// 等线能用，返回现在的编号。它正在激活或者换版本时等一会儿，确定起不来就马上说明原因。
    fn ready(&self, strand: &str) -> Result<StrandId, String> {
        let id = self
            .id(strand)
            .ok_or_else(|| format!("there is no strand {strand}"))?;
        let settled =
            |rt: &Runtime| self.console.stopping() || !matches!(rt.health(id), Some(Health::Busy));
        let end = Instant::now() + self.wait;
        while !self
            .rt
            .run_until(TICK.min(end - Instant::now().min(end)), settled)
        {
            if Instant::now() >= end {
                return Err(format!("{strand} is not active yet"));
            }
        }
        if self.console.stopping() {
            return Err("the host is stopping".into());
        }
        match self.rt.health(id) {
            Some(Health::Active) => self.rt.current(id),
            Some(Health::Down(reason)) => return Err(format!("{strand} is not active: {reason}")),
            Some(Health::Busy) => return Err(format!("{strand} is not active yet")),
            None => None,
        }
        .ok_or_else(|| format!("{strand} was removed"))
    }
    fn bound(&self, id: StrandId) -> Result<Arc<Tools<'r>>, String> {
        if self.rt.state(id) == Some(State::Active) {
            if let Some(tools) = self.bound.lock().unwrap().get(&id).cloned() {
                return Ok(tools);
            }
        }
        // 编号不会复用。查询运行时和绑定工具时都不持有缓存锁。
        let tools = Arc::new(Tools::bind(self.rt, id)?);
        let ids: Vec<_> = self.bound.lock().unwrap().keys().copied().collect();
        let stale: Vec<_> = ids.into_iter()
            .filter(|&key| self.rt.state(key) != Some(State::Active))
            .collect();
        let mut bound = self.bound.lock().unwrap();
        for key in stale {
            bound.remove(&key);
        }
        bound.insert(id, tools.clone());
        Ok(tools)
    }
    fn call(
        &self,
        strand: &str,
        tool: &str,
        args: &str,
        limit: Option<Duration>,
    ) -> Result<Response<'r>, Failure> {
        let id = self.ready(strand)?;
        let result =
            self.bound(id).and_then(|t| t.call_within(tool, args, self.draft_ttl, limit));
        result.map_err(|e| {
            let at = self.rt.fault_place(id, &e);
            let moved = self.rt.current(id) != Some(id);
            let reason = if moved || self.rt.health(id) == Some(Health::Busy) {
                format!("{e} ({strand} is being replaced or is stopping)")
            } else {
                e
            };
            Failure {
                reason,
                code: None,
                at,
            }
        })
    }
    fn tools(&self) -> Value {
        let docs: Vec<Value> = self
            .strands()
            .into_keys()
            .filter_map(|name| {
                let id = self.ready(&name).ok()?;
                if self.rt.image_info(id)?.tools.is_empty() {
                    return None;
                }
                match self.bound(id) {
                    Ok(t) => Some(t.document().clone()),
                    Err(e) => {
                        eprintln!("skipped the tools of strand {name}: {e}");
                        None
                    }
                }
            })
            .collect();
        json!({ "strands": docs })
    }
    fn replace(&self, images: &[PathBuf]) -> Result<(), Failure> {
        let _turn = self.replacing.lock().unwrap();
        if self.console.stopping() {
            return Err("the host is stopping".into());
        }
        let ids = self.rt.update(images)?;
        // 由别的线插入的，拆出时名字也要跟着去掉，不记在这里。
        let plugins: BTreeMap<_, _> = self.rt.inserted().into_iter().collect();
        let mut names = self.names.lock().unwrap();
        for id in ids {
            // 刚换好就又换了一次时，按现在的编号找名字。
            let now = self.rt.current(id).unwrap_or(id);
            if let Some(name) = self.rt.strand_name(now) {
                if !plugins.contains_key(&name) {
                    names.insert(name, id);
                }
            }
        }
        self.replaced.fetch_add(1, SeqCst);
        drop(names);
        // 回答成功时，新结构的数据已经在盘上。
        if self.saves {
            let saved = self.rt.save(self.wait);
            saved.map_err(|e| Failure {
                reason: format!("the new version is in use, but its data was not saved: {e}"),
                code: Some("not_saved"),
                at: None,
            })?;
        }
        Ok(())
    }

    /// 每根线都有结果了。
    fn settled(&self) -> bool {
        !self
            .strands()
            .values()
            .any(|id| self.rt.health(*id) == Some(Health::Busy))
    }
    /// 线从好变坏、从坏变好时各报告一次。
    fn report_health(&self, known: &mut BTreeMap<String, Health>) {
        let strands = self.strands();
        known.retain(|name, _| strands.contains_key(name));
        for (name, id) in strands {
            let now = match self.rt.health(id) {
                None | Some(Health::Busy) => continue,
                Some(now) => now,
            };
            if known.get(&name) == Some(&now) {
                continue;
            }
            match &now {
                Health::Down(reason) => {
                    let id = self.rt.current(id).unwrap_or(id);
                    let at = self.rt.fault_place(id, reason);
                    let code = self.rt.down_code(id).map(|c| match c {
                        DownCode::MissingDependency => "missing_dependency",
                        DownCode::SavedData => "saved_data",
                    });
                    let hint = crate::hints(self.rt, id, false);
                    let reason = format!("{reason}{hint}");
                    self.console.broke(Some(&name), &reason, code, at)
                }
                _ => self
                    .console
                    .event(json!({"event": "active", "strand": name})),
            }
            known.insert(name, now);
        }
    }
    /// 返回线有没有变化。
    fn report_events(&self) -> bool {
        let mut changed = false;
        for event in self.rt.take_events() {
            match &event {
                Event::Activated { .. } | Event::Committed { .. } => changed = true,
                Event::KeyRefused {
                    name, key, reason, ..
                } => self
                    .console
                    .fault(Some(name), &format!("cannot use key {key}: {reason}")),
                Event::Unsaved { name, reason } => self
                    .console
                    .fault(Some(name), &format!("cannot save the data: {reason}")),
                Event::Reinserted {
                    name,
                    owner,
                    error: Some(e),
                    ..
                } => self.console.fault(
                    Some(name),
                    &format!(
                        "{owner} inserted it last time, but it could not be inserted again: {e}"
                    ),
                ),
                _ => {}
            }
            log(&event);
        }
        changed
    }
    fn listen(&self, overrides: &BTreeMap<String, String>) {
        for tried in self.rt.listen(overrides) {
            match tried.address {
                Ok(mut address) => {
                    // 监听全部网卡时，给出本机能打开的地址。
                    if address.ip().is_unspecified() {
                        address.set_ip(match address.ip() {
                            std::net::IpAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
                            std::net::IpAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
                        });
                    }
                    self.console.event(json!({
                        "event": "listening",
                        "strand": tried.strand,
                        "address": address.to_string(),
                        "declared": tried.declared,
                    }))
                }
                Err(e) => self.console.fault(Some(&tried.strand), &e),
            }
        }
    }
}

/// 日志写到标准错误。正常的织入和拆出不写，免得淹没应用自己的日志。
pub(crate) fn log(event: &Event) {
    let line = match event {
        Event::Log { name, msg, .. } => format!("{name}: {msg}"),
        Event::Fault { name, detail, .. } => format!("{name} broke: {detail}"),
        Event::KeyRefused {
            name, key, reason, ..
        } => format!("{name} cannot use key {key}: {reason}"),
        Event::Unsaved { name, reason } => format!("cannot save the data of {name}: {reason}"),
        Event::Replaced { upgrade, error } => {
            let word = |did, would| if error.is_none() { did } else { would };
            let list = |names: Vec<&str>| (!names.is_empty()).then(|| names.join(", "));
            let members = list(upgrade.members.iter().map(|m| m.name.as_str()).collect());
            let inserted = list(upgrade.inserted.iter().map(|i| i.name.as_str()).collect());
            let removed = list(upgrade.removed.iter().map(|r| r.name.as_str()).collect());
            let what = [
                members.map(|m| format!("{} {m}", word("replaced", "replace"))),
                inserted.map(|i| format!("{} {i}", word("inserted", "insert"))),
                removed.map(|r| format!("{} {r}", word("removed", "remove"))),
            ];
            let what: Vec<_> = what.into_iter().flatten().collect();
            let what = what.join(", ");
            match error {
                None => format!("{} {what}", upgrade.name),
                Some(e) => format!("{} could not {what}: {e}", upgrade.name),
            }
        }
        Event::Reinserted {
            name, owner, error, ..
        } => match error {
            None => format!("{name}, inserted by {owner} last time, was inserted again"),
            Some(e) => {
                format!("{name}, inserted by {owner} last time, could not be inserted again: {e}")
            }
        },
        Event::Rewoven { name, error, .. } => match error {
            None => format!("{name} was replaced by its new version"),
            Some(e) => format!("{name} could not be replaced by its new version: {e}"),
        },
        Event::Failed { .. }
        | Event::Violation { .. }
        | Event::Drift { .. }
        | Event::Resumed { .. }
        | Event::Removed {
            unmapped: Some(false),
            ..
        } => format!("{event:?}"),
        _ => return,
    };
    if matches!(event, Event::Log { .. }) {
        eprintln!("{line}");
    } else {
        crate::say(line);
    }
}

/// 读标准输入。读到结尾就关上通道，等于 stop。它可能一直停在读上，所以不等它结束。
fn read_lines() -> mpsc::Receiver<Vec<u8>> {
    let (send, lines) = mpsc::channel();
    thread::spawn(move || {
        let mut input = io::stdin().lock();
        loop {
            let mut line = vec![];
            match input.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            if !line.trim_ascii().is_empty() && send.send(line).is_err() {
                return;
            }
        }
    });
    lines
}

pub fn run(rt: Arc<Runtime>, console: &Arc<Console>, options: Options) -> Result<(), String> {
    let host = Host {
        rt: &rt,
        console,
        wait: options.wait.unwrap_or(WAIT),
        draft_ttl: options.draft_ttl,
        names: Default::default(),
        bound: Default::default(),
        drafts: Default::default(),
        replacing: Default::default(),
        replaced: Default::default(),
        saves: options.saves,
    };
    // 哪根线的织入体死循环，都不挡住别的线和后面的命令。
    rt.set_weave_patience(PATIENCE);
    let mut residents = vec![];
    let started = start(&host, &options, &mut residents);
    if let Err(e) = started {
        console.fault(None, &e);
        residents.iter().for_each(Resident::stop);
        rt.unweave_all();
        return Err(e);
    }
    let mut known = BTreeMap::new();
    let (done, unfinished) = mpsc::channel::<()>();
    let started = thread::scope(|scope| {
        let host = &host;
        // 换线、启动和报告都可能要等，所以收命令不能放在主线程上。
        let commands = x_runtime::thread("x-control").spawn_scoped(scope, move || {
            let lines = read_lines();
            while !console.stopping() {
                let line = match lines.recv_timeout(TICK) {
                    Ok(line) => line,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };
                let req = match Request::parse(&line) {
                    Ok(req) => req,
                    Err((id, e)) => {
                        console.error(&id, &e);
                        continue;
                    }
                };
                let id = req.id.clone();
                if req.op == "stop" {
                    if let Err(e) = req.done() {
                        console.error(&id, &e);
                        continue;
                    }
                    *console.stop.lock().unwrap() = Some(id);
                    break;
                }
                let spawned = x_runtime::thread("x-request").spawn_scoped(scope, move || host.handle(req));
                if let Err(e) = spawned {
                    console.error(&id, &format!("the host cannot start a new thread: {e}"));
                }
            }
            console.stopping.store(true, SeqCst);
        });
        // 每根线都激活了或者确定起不来，才算准备好。一直在等的线不能挡住别的线。
        let end = Instant::now() + host.wait;
        while !rt.run_until(TICK, |_| console.stopping() || host.settled()) {
            if Instant::now() >= end {
                break;
            }
        }
        let mut seen = 0;
        let mut first = true;
        let mut unused = vec![];
        while commands.is_ok() && !console.stopping() {
            let changed = host.report_events() || seen != host.replaced.load(SeqCst);
            seen = host.replaced.load(SeqCst);
            host.report_health(&mut known);
            // 刚启动时名字写错了也说，以后只说类型对不上的，别的可能是提前记下的。
            if changed || first {
                let now = rt.unused_allowed(first);
                for (strand, why) in now.iter().filter(|u| !unused.contains(*u)) {
                    console.fault(Some(strand), why);
                }
                unused = now;
            }
            if let (true, Some(overrides)) = (changed || first, &options.serve) {
                host.listen(overrides);
            }
            if std::mem::take(&mut first) {
                console.event(json!({"event": "ready"}));
            }
            rt.run_until(TICK, |_| console.stopping());
        }
        let guard = console.clone();
        let host_rt = rt.clone();
        thread::spawn(move || {
            if unfinished.recv_timeout(STOP) == Err(mpsc::RecvTimeoutError::Timeout) {
                // 停不下来的那次调用不算，它以前的都存好。
                let _ = host_rt.flush();
                let reason =
                    format!("it did not stop within {STOP:?} and was ended by force; an undo may be in an endless loop");
                eprintln!("{}: {reason}", crate::name());
                guard.stopped(Some(&reason));
                std::process::exit(1);
            }
        });
        residents.iter().for_each(Resident::stop);
        // 等答复的请求按不同意处理，草稿作废，正在做的调用随着线拆出而取消。
        console.approvals.lock().unwrap().clear();
        host.drafts.lock().unwrap().clear();
        rt.unweave_all();
        commands
            .map(drop)
            .map_err(|e| format!("the host cannot start a new thread: {e}"))
    });
    // 每个命令都回答过了。
    residents.clear();
    let saved = rt.flush();
    drop(done);
    host.report_events();
    console.stopped(saved.as_ref().err().map(String::as_str));
    started.and(saved)
}

/// 织入命令行里的镜像，启动常驻工具。
fn start(host: &Host, options: &Options, residents: &mut Vec<Resident>) -> Result<(), String> {
    let rt = host.rt;
    let mut ids = vec![];
    for image in &options.images {
        let id = rt.weave(image)?;
        let name = rt.strand_name(id).unwrap_or_default();
        if host
            .names
            .lock()
            .unwrap()
            .insert(name.clone(), id)
            .is_some()
        {
            return Err(format!(
                "more than one strand is named {name}, so control commands cannot tell them apart"
            ));
        }
        ids.push(id);
    }
    rt.weave_inserted();
    let listens = |addr: &String| {
        ids.iter()
            .filter_map(|id| rt.image_info(rt.current(*id)?))
            .any(|info| info.listens.contains_key(addr))
    };
    if let Some(addr) = options
        .serve
        .iter()
        .flat_map(BTreeMap::keys)
        .find(|a| !listens(a))
    {
        return Err(format!(
            "--listen names an undeclared listen address {addr}"
        ));
    }
    for (i, tool, json) in &options.keeps {
        let (console, name) = (host.console.clone(), tool.clone());
        let strand = rt.strand_name(ids[*i]).unwrap_or_default();
        let notify = move |notice| match notice {
            Notice::Returned(value) => console.event(json!({
                "event": "returned", "strand": strand, "tool": name, "value": value,
            })),
            Notice::Failed(e, pause) => console.fault(
                Some(&strand),
                &format!("resident tool {name} failed and starts again in {pause:?}: {e}"),
            ),
            Notice::Interrupted | Notice::Gone => {}
        };
        residents.push(Resident::start(
            rt.clone(),
            ids[*i],
            tool.clone(),
            json.clone(),
            notify,
        )?);
    }
    Ok(())
}
