//! 连接 MCP 服务，用别人写好的工具。
//!
//! 服务有两种：启动一个程序，用标准输入输出说话；或者连一个网址。协议有两代：2025-11-25 和更早的
//! 要先打招呼，2026-07-28 起不用。现有的服务大多是旧的，所以先按旧的来，对方说不会再换新的。反过来
//! 不行：有些旧服务收到打招呼以前的请求会直接退出。
//!
//! 接口都是阻塞的，几个线程可以同时用。丢掉 [`Server`]，或者调用 [`Server::stop`]，就停掉服务。

mod checked;
pub use checked::{Binding, CheckedError, Snapshot, Transport};
mod config;
mod pipe;
mod process;
pub use process::StdioContext;
mod proxy;
mod reap;
pub use reap::{ReapStatus, ReapTicket};
mod tools;
mod web;
mod wire;

use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{channel, Receiver},
        Arc, Mutex, MutexGuard, OnceLock, Weak,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{json, Value};

pub use config::read;
use pipe::Pipe;
use tools::Entry;
use web::{Mode, Web};
use wire::{Fault, Inbox};

/// 打招呼的那一代里最新的版本。
const OLD: &str = "2025-11-25";
/// 不打招呼的那一代。
const NEW: &str = "2026-07-28";

/// 一个服务的设置。
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub name: String,
    pub how: How,
}

#[derive(Clone, PartialEq)]
pub enum How {
    /// 启动一个程序，用标准输入输出说话。
    Stdio {
        command: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
    },
    /// Streamable HTTP。
    Http {
        url: String,
        headers: Vec<(String, String)>,
    },
}

/// 参数、环境变量和请求头里常常有 key，不打印。
impl std::fmt::Debug for How {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Stdio { command, .. } => f
                .debug_struct("Stdio")
                .field("command", command)
                .finish_non_exhaustive(),
            Self::Http { .. } => f.debug_struct("Http").finish_non_exhaustive(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    /// 参数的 JSON Schema，和服务给的一样。
    pub input_schema: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    /// 图片文件的内容。
    Picture(Vec<u8>),
}

/// 一个连上的服务。
pub struct Server(Arc<Core>);

struct Core {
    name: String,
    audit: checked::Audit,
    link: Link,
    next: AtomicU64,
    /// 对方是新的一代。
    new: OnceLock<()>,
    tools: Mutex<Vec<Entry>>,
    /// 会话过期时，几个线程里只有一个去重新打招呼。
    renewing: Mutex<()>,
    inbox: Inbox,
}

enum Link {
    Pipe(Pipe),
    Web(Arc<Web>),
}

impl Server {
    /// 启动或者连上服务，并且问好它有哪些工具。`limit` 要留够：用 `npx` 启动的服务第一次要先下载。
    pub fn start(config: &Config, limit: Duration) -> Result<Self, String> {
        Self::start_inner(config, limit, None, None)
    }

    /// 由可信宿主在启动时绑定不含凭据的目标和配置代。不会授予网络或工具权限。
    pub fn start_bound(config: &Config, binding: Binding, limit: Duration) -> Result<Self, String> {
        Self::start_inner(config, limit, Some(binding), None)
    }

    /// 按审批时的目录和环境启动本地程序。调用方另行核实程序身份和参数。
    /// 不接受相对路径、显式环境覆盖或 HTTP，不回退到其他启动方式。
    pub fn start_with_context(
        config: &Config,
        binding: Binding,
        context: &StdioContext,
        limit: Duration,
    ) -> Result<Self, String> {
        if !matches!(&config.how, How::Stdio { env, .. } if env.is_empty()) {
            return Err(
                "a verified start only accepts stdio servers without an explicit environment"
                    .into(),
            );
        }
        // 程序可能在握手失败、超时或 stderr 中回显继承值。
        Self::start_inner(config, limit, Some(binding), Some(context))
            .map_err(|_| "could not start the local MCP server in the verified context".into())
    }

    fn start_inner(
        config: &Config,
        limit: Duration,
        binding: Option<Binding>,
        context: Option<&StdioContext>,
    ) -> Result<Self, String> {
        let wrong = |e: String| format!("cannot connect to MCP server `{}`: {e}", config.name);
        let (give, changes) = channel();
        let inbox = Inbox::new(give);
        let link = match &config.how {
            How::Stdio { command, args, env } => {
                let ready = match context {
                    Some(snapshot) => snapshot.command(command, args),
                    None => process::command(command, args, env),
                }
                .map_err(wrong)?;
                Link::Pipe(Pipe::start(command, ready, inbox.clone()).map_err(wrong)?)
            }
            How::Http { url, headers } => Link::Web(Arc::new(
                Web::new(url, headers, inbox.clone()).map_err(wrong)?,
            )),
        };
        Self::open(&config.name, link, inbox, changes, binding, limit).map_err(wrong)
    }

    fn open(
        name: &str,
        link: Link,
        inbox: Inbox,
        changes: Receiver<()>,
        binding: Option<Binding>,
        limit: Duration,
    ) -> Result<Self, String> {
        // 从这里起，出错返回时会丢掉 server，已经启动的程序跟着停掉。
        let server = Self(Arc::new(Core {
            name: name.into(),
            audit: checked::Audit::new(binding),
            link,
            next: AtomicU64::new(1),
            new: OnceLock::new(),
            tools: Mutex::default(),
            renewing: Mutex::default(),
            inbox,
        }));
        let core = &server.0;
        let until = after(limit);
        let start = || {
            let able = core.hello(until)?;
            *lock(&core.tools) = core.list(until)?;
            Ok(able)
        };
        let able: Value = start().map_err(|e| match (e, &core.link) {
            (Fault::Late, Link::Pipe(p)) => {
                format!(
                    "not ready after {} seconds{}",
                    limit.as_secs(),
                    p.last_words()
                )
            }
            (Fault::Late, _) => format!("no answer after {} seconds", limit.as_secs()),
            (e, _) => e.to_string(),
        })?;
        if able["tools"]["listChanged"] == true {
            core.listen();
        }
        let weak = Arc::downgrade(core);
        thread::spawn(move || keep_up(weak, changes));
        Ok(server)
    }

    pub fn tools(&self) -> Vec<Tool> {
        lock(&self.0.tools).iter().map(|e| e.tool.clone()).collect()
    }

    /// 用一个工具。工具自己说失败时返回 `Err`，内容是它说的原因。
    pub fn call(&self, tool: &str, args: Value, limit: Duration) -> Result<Vec<Content>, String> {
        let args = match args {
            Value::Null => json!({}),
            Value::Object(_) => args,
            _ => return Err("tool arguments must be an object".into()),
        };
        let extra = lock(&self.0.tools)
            .iter()
            .find(|e| e.tool.name == tool)
            .map(|e| e.headers(&args));
        let params = json!({"name": tool, "arguments": args});
        match self.0.ask_again(
            "tools/call",
            params,
            &extra.unwrap_or_default(),
            after(limit),
        ) {
            Ok(v) => tools::result(&v),
            Err(Fault::Late) => Err(format!(
                "{tool} gave no result in {} seconds; stopped waiting",
                limit.as_secs()
            )),
            Err(e @ Fault::Refused { .. }) => Err(format!("{tool} cannot be used: {e}")),
            Err(e) => Err(format!("MCP server `{}` failed: {e}", self.0.name)),
        }
    }

    /// 还能不能用。程序退出了、网址连不上，就是 `false`。
    pub fn is_running(&self) -> bool {
        match &self.0.link {
            Link::Pipe(p) => p.is_running(),
            Link::Web(w) => w.is_running(),
        }
    }

    /// 停掉服务。正在用的调用马上返回错误；程序在后台清理，两秒宽限后请求强制结束。回收确认见 abort_and_reap。
    pub fn stop(&self) {
        match &self.0.link {
            Link::Pipe(p) => p.close(),
            Link::Web(w) => w.close(),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 服务说工具变了，就重新问一遍。`Server` 丢掉以后结束。
fn keep_up(core: Weak<Core>, changes: Receiver<()>) {
    while changes.recv().is_ok() {
        while changes.try_recv().is_ok() {}
        let Some(core) = core.upgrade() else { return };
        if let Ok(tools) = core.list(after(Duration::from_secs(30))) {
            *lock(&core.tools) = tools;
        }
    }
}

impl Core {
    /// 和服务谈好用哪一代协议，返回它会什么。
    fn hello(&self, until: Instant) -> Result<Value, Fault> {
        let fault = match self.shake(until) {
            Ok(able) => return Ok(able),
            Err(fault @ (Fault::Refused { .. } | Fault::Status(400 | 404 | 405, _))) => fault,
            Err(fault) => return Err(fault),
        };
        let _ = self.new.set(());
        if let Link::Web(w) = &self.link {
            w.set_mode(Mode::New { version: NEW });
        }
        let found = match self.ask(
            "server/discover",
            json!({}),
            &[],
            until.min(after(Duration::from_secs(10))),
        ) {
            Ok(found) => found,
            Err(e) if e.is_new() => {
                return Err(Fault::Broken(format!(
                    "protocol version mismatch; this client supports {NEW} and earlier: {e}"
                )))
            }
            // 两代都不行，第一次的原因更有用。
            Err(_) => return Err(fault),
        };
        match found["supportedVersions"].as_array() {
            Some(all) if !all.iter().any(|v| v == NEW) => {
                let all: Vec<_> = all.iter().filter_map(Value::as_str).collect();
                Err(Fault::Broken(format!(
                    "the server only supports protocol {}; this client supports {NEW} and earlier",
                    all.join(", ")
                )))
            }
            _ => Ok(found["capabilities"].clone()),
        }
    }

    /// 旧的一代：打招呼。
    fn shake(&self, until: Instant) -> Result<Value, Fault> {
        let me = json!({"protocolVersion": OLD, "capabilities": {}, "clientInfo": me()});
        let got = self.ask("initialize", me, &[], until)?;
        if let Link::Web(w) = &self.link {
            w.agreed(got["protocolVersion"].as_str().unwrap_or(OLD));
        }
        self.tell("notifications/initialized", json!({}), until);
        Ok(got["capabilities"].clone())
    }

    fn list(&self, until: Instant) -> Result<Vec<Entry>, Fault> {
        let mut all = Vec::new();
        let mut params = json!({});
        // 页数有上限，免得对方一直说“还有”。
        for _ in 0..100 {
            let page = match self.ask_again("tools/list", params.clone(), &[], until) {
                // 没有工具的服务。
                Err(Fault::Refused { code: -32601, .. }) => break,
                page => page?,
            };
            all.extend(
                page["tools"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Entry::read),
            );
            match page["nextCursor"].as_str() {
                Some(next) if params["cursor"] != next => params = json!({"cursor": next}),
                _ => break,
            }
        }
        Ok(all)
    }

    /// 让服务在工具变化时说一声。
    fn listen(&self) {
        match &self.link {
            // 旧的一代，程序会直接说。
            Link::Pipe(p) => {
                if self.new.get().is_some() {
                    let params = json!({"notifications": {"toolsListChanged": true}});
                    p.tell(&self.message("subscriptions/listen", params, Some("listen".into())));
                }
            }
            Link::Web(w) => {
                let web = w.clone();
                thread::spawn(move || web.listen());
            }
        }
    }

    fn message(&self, method: &str, mut params: Value, id: Option<Value>) -> Value {
        if self.new.get().is_some() {
            params["_meta"] = meta(NEW);
        }
        let mut message = json!({"jsonrpc": "2.0", "method": method, "params": params});
        if let Some(id) = id {
            message["id"] = id;
        }
        message
    }

    fn tell(&self, method: &str, params: Value, until: Instant) {
        let message = self.message(method, params, None);
        match &self.link {
            Link::Pipe(p) => p.tell(&message),
            Link::Web(w) => w.tell(&message, until),
        }
    }

    fn ask(
        &self,
        method: &str,
        params: Value,
        extra: &[(String, String)],
        until: Instant,
    ) -> Result<Value, Fault> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let message = self.message(method, params, Some(id.into()));
        let got = match &self.link {
            Link::Pipe(p) => p.ask(id, &message, until),
            Link::Web(w) => w.ask(id, &message, extra, until),
        };
        if matches!(got, Err(Fault::Late)) && method != "initialize" {
            self.cancel(id);
        }
        let mut reply = got?;
        match reply.get("error") {
            Some(error) => Err(Fault::refused(error)),
            None => Ok(reply["result"].take()),
        }
    }

    /// 不等了，告诉服务可以停下。新的一代用网址时，断开连接就是取消。
    fn cancel(&self, id: u64) {
        let new = self.new.get().is_some();
        let message = self.message(
            "notifications/cancelled",
            json!({"requestId": id, "reason": "timeout"}),
            None,
        );
        match &self.link {
            Link::Pipe(p) => p.tell(&message),
            Link::Web(_) if new => {}
            Link::Web(w) => {
                let web = w.clone();
                thread::spawn(move || web.tell(&message, after(Duration::from_secs(5))));
            }
        }
    }

    /// 会话过期了就重新打招呼，再问一次。
    fn ask_again(
        &self,
        method: &str,
        params: Value,
        extra: &[(String, String)],
        until: Instant,
    ) -> Result<Value, Fault> {
        let Link::Web(web) = &self.link else {
            return self.ask(method, params, extra, until);
        };
        let before = web.session();
        match self.ask(method, params.clone(), extra, until) {
            Err(Fault::Expired) => {}
            got => return got,
        }
        {
            let _one = lock(&self.renewing);
            if web.session() == before {
                self.audit.renew();
                self.shake(until)?;
                self.inbox.changed();
            }
        }
        self.ask(method, params, extra, until)
    }
}

fn me() -> Value {
    json!({"name": "xloom", "version": env!("CARGO_PKG_VERSION")})
}

/// 新的一代，每次请求都要带上这些。
fn meta(version: &str) -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": version,
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": me(),
    })
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 这么久以后。长得离谱时按一年算。
fn after(limit: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(limit)
        .unwrap_or_else(|| now + Duration::from_secs(365 * 24 * 3600))
}
