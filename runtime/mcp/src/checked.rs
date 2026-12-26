//! 只核验当前连接的声明，不替宿主判断授权或参数风险。
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Transport {
    Stdio,
    Http,
}

/// 宿主分配的非敏感编号，不得用令牌、请求头、路径或参数填充。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Binding {
    pub target: u64,
    pub configuration: u64,
}

/// 不可修改或复制。声明为完整 JSON 值的重新编码，保留扩展字段，不保留空白。
#[derive(PartialEq, Eq)]
pub struct Snapshot {
    binding: Binding,
    transport: Transport,
    session: u64,
    table: u64,
    name: String,
    declaration: Vec<u8>,
}
impl Snapshot {
    pub fn binding(&self) -> Binding {
        self.binding
    }
    pub fn transport(&self) -> Transport {
        self.transport
    }
    pub fn session(&self) -> u64 {
        self.session
    }
    pub fn table(&self) -> u64 {
        self.table
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn declaration(&self) -> &[u8] {
        &self.declaration
    }
}

/// 仅指 tools/call，核验可能已经发送 tools/list。两种失败都不得自动重试。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CheckedError {
    NotSent,
    MayHaveRun,
}

type Catalog = BTreeMap<String, Vec<u8>>;
pub(super) struct Audit {
    binding: Binding,
    session: AtomicU64,
    catalog: Mutex<Option<Catalog>>,
}

fn fresh() -> u64 {
    static NEXT: Mutex<u64> = Mutex::new(0);
    let mut next = lock(&NEXT);
    *next = next.checked_add(1).expect("session generation exhausted");
    *next
}

impl Audit {
    pub(super) fn new(binding: Option<Binding>) -> Self {
        Self {
            binding: binding.unwrap_or_else(|| Binding {
                target: fresh(),
                configuration: fresh(),
            }),
            session: AtomicU64::new(fresh()),
            catalog: Mutex::default(),
        }
    }
    pub(super) fn renew(&self) {
        self.session.store(fresh(), Ordering::Release);
    }
}

impl Server {
    /// 取消专用连接的全部调用。不续期、不等待远端确认；调用方需回收调用线程。
    pub fn abort(&self) {
        match &self.0.link {
            Link::Pipe(p) => p.close(),
            Link::Web(w) => w.abort(),
        }
    }

    /// 重新读取所有页。并发续期或另一核验在途时直接拒绝，不排队。
    pub fn snapshot(&self, name: &str, limit: Duration) -> Result<Snapshot, CheckedError> {
        let _guard = self
            .0
            .renewing
            .try_lock()
            .map_err(|_| CheckedError::NotSent)?;
        self.inspect(name, after(limit))
            .ok_or(CheckedError::NotSent)
    }

    fn transport(&self) -> Option<Transport> {
        match &self.0.link {
            Link::Pipe(p) if p.is_running() => Some(Transport::Stdio),
            Link::Web(w) if w.pinned() => Some(Transport::Http),
            _ => None,
        }
    }

    fn inspect(&self, name: &str, until: Instant) -> Option<Snapshot> {
        let c = &self.0;
        let transport = self.transport()?;
        let session = c.audit.session.load(Ordering::Acquire);
        let start = c.inbox.generation();
        let Some(catalog) = self.catalog(start, until) else {
            c.inbox.invalidate();
            return None;
        };
        if c.inbox.generation() != start
            || self.transport() != Some(transport)
            || Instant::now() >= until
        {
            return None;
        }
        let mut previous = lock(&c.audit.catalog);
        let changed = previous.as_ref() != Some(&catalog);
        if changed {
            *previous = Some(catalog);
            c.inbox.invalidate();
        }
        let table = start.checked_add(u64::from(changed))?;
        if c.inbox.generation() != table {
            return None;
        }
        let declaration = previous.as_ref()?.get(name)?.clone();
        Some(Snapshot {
            binding: c.audit.binding,
            transport,
            session,
            table,
            name: name.into(),
            declaration,
        })
    }

    fn catalog(&self, table: u64, until: Instant) -> Option<Catalog> {
        let mut out = Catalog::new();
        let mut seen = std::collections::HashSet::new();
        let mut params = json!({});
        let mut budget = wire::MAX;
        for _ in 0..100 {
            let page = self.request("tools/list", params, table, until, &mut false)?;
            for item in page.get("tools")?.as_array()? {
                let entry = Entry::read(item)?;
                let name = entry.tool.name;
                if name.trim().is_empty()
                    || name.chars().any(char::is_control)
                    || !item["inputSchema"].is_object()
                {
                    return None;
                }
                let bytes = serde_json::to_vec(item).ok()?;
                budget = budget.checked_sub(bytes.len())?;
                if out.insert(name, bytes).is_some() {
                    return None;
                }
            }
            match page.get("nextCursor") {
                None | Some(Value::Null) => return Some(out),
                Some(Value::String(s)) if !s.is_empty() && seen.insert(s.clone()) => {
                    budget = budget.checked_sub(s.len())?;
                    params = json!({"cursor":s})
                }
                _ => return None,
            }
        }
        None
    }

    fn request(
        &self,
        method: &str,
        params: Value,
        table: u64,
        until: Instant,
        sent: &mut bool,
    ) -> Option<Value> {
        let c = &self.0;
        let valid = || {
            Instant::now() < until && c.inbox.generation() == table && self.transport().is_some()
        };
        if !valid() {
            return None;
        }
        let id = c.next.fetch_add(1, Ordering::Relaxed);
        let msg = c.message(method, params, Some(id.into()));
        let guard = || {
            if !valid() {
                return Err(Fault::Late);
            }
            *sent = true;
            Ok(())
        };
        let mut reply = match &c.link {
            Link::Pipe(p) => p.ask_guarded(id, &msg, until, guard),
            Link::Web(w) => w.pinned_ask(id, &msg, until, guard),
        }
        .ok()?;
        if !valid() || reply.get("error").is_some() || reply["id"] != id {
            return None;
        }
        Some(reply.get_mut("result")?.take())
    }

    /// 消耗快照，在同一会话复核声明后至多发出一个 tools/call。成功返回 MCP 原始 result。
    pub fn call_once(
        &self,
        expected: Snapshot,
        args: Value,
        limit: Duration,
    ) -> Result<Value, CheckedError> {
        use CheckedError::*;
        let until = after(limit);
        let c = &self.0;
        let _guard = c.renewing.try_lock().map_err(|_| NotSent)?;
        if !args.is_object()
            || expected.session != c.audit.session.load(Ordering::Acquire)
            || expected.table != c.inbox.generation()
            || self.inspect(&expected.name, until).as_ref() != Some(&expected)
        {
            return Err(NotSent);
        }
        let mut sent = false;
        let params = json!({"name":expected.name,"arguments":args});
        match self.request("tools/call", params, expected.table, until, &mut sent) {
            Some(v) if v.is_object() => Ok(v),
            _ => {
                c.inbox.invalidate();
                Err(if sent { MayHaveRun } else { NotSent })
            }
        }
    }
}
