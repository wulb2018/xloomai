//! Private broker only. Every operation re-resolves its own trusted inputs.
use super::*;
use crate::child::Stop;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
mod connector;
mod launch;
mod leaf;
pub use connector::{Connector, Tool};
pub use launch::{Completion, Launch};
pub use leaf::{Leaf, Tree};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Program,
    Command,
    Connector,
    ReadFile,
    WriteFile,
    CreateFile,
    ReadTree,
    WriteTree,
}
impl Provider {
    fn name(self) -> &'static str {
        match self {
            Self::Program => "local-program-v1",
            Self::Command => "local-command-v1",
            Self::Connector => "connector-tool-v1",
            Self::ReadFile => "local-read-file-v1",
            Self::WriteFile => "local-write-file-v1",
            Self::CreateFile => "local-create-file-v1",
            Self::ReadTree => "local-tree-read-v1",
            Self::WriteTree => "local-tree-write-v1",
        }
    }
}
/// Supplied by the authenticated broker, never deserialized from a page.
#[derive(Clone, Copy)]
pub struct Subject<'a> {
    pub principal: &'a str,
    pub publisher: &'a str,
    pub app: &'a str,
    pub version: &'a str,
    pub purpose: &'a str,
    pub policy_version: i64,
    pub generation: i64,
    pub verified: bool,
    pub sensitive: bool,
    pub delegated: bool,
    pub preview: bool,
}
fn valid(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}

struct Scope {
    provider: Provider,
    operation: &'static str,
    capability: &'static str,
    object: String,
    directory: Option<String>,
    limits: Value,
    display: PathBuf,
}
impl Scope {
    fn binding(&self, s: &Subject<'_>) -> Value {
        json!({"scope":{"app":s.app,"publisher":s.publisher,"principal":s.principal,
            "provider":self.provider.name(),"operation":self.operation,"object_key":self.object,
            "limits":json!([s.version,self.limits]).to_string()},
            "capability":self.capability,"purpose":s.purpose,"directory_key":self.directory,
            "policy_version":s.policy_version,"generation":s.generation})
    }
}
fn digest(v: Value) -> String {
    sha256::hex(v.to_string().as_bytes())
}
fn identity(id: (u64, Vec<u8>), created: SystemTime) -> io::Result<String> {
    let birth = created
        .duration_since(UNIX_EPOCH)
        .map_err(|_| deny())?
        .as_nanos();
    if birth == 0 {
        return Err(deny());
    }
    Ok(format!("{:x}:{birth:x}:{}", id.0, sha256::hex(&id.1)))
}
fn folder(root: &Root, path: &Path) -> io::Result<String> {
    if !path.is_absolute() {
        return Err(deny());
    }
    Ok(digest(json!([
        identity(root.directory_identity()?, root.directory_created()?)?,
        sha256::hex(path.as_os_str().as_encoded_bytes())
    ])))
}

pub enum Action<'a> {
    Program(&'a Launch<'a>),
    Command(&'a Launch<'a>),
    Tool(&'a Tool<'a>),
    ReadFile(&'a Leaf<'a>),
    WriteFile(&'a Leaf<'a>),
    CreateFile(&'a Leaf<'a>),
    ReadTree(&'a Tree<'a>),
    WriteTree(&'a Tree<'a>),
}
impl Action<'_> {
    fn scope(&self) -> io::Result<Scope> {
        match self {
            Self::Program(l) => Ok(l.prepare(Provider::Program)?.scope),
            Self::Command(l) => Ok(l.prepare(Provider::Command)?.scope),
            Self::Tool(t) => t.scope(),
            Self::ReadFile(l) => l.scope(Provider::ReadFile),
            Self::WriteFile(l) => l.scope(Provider::WriteFile),
            Self::CreateFile(l) => l.scope(Provider::CreateFile),
            Self::ReadTree(t) => t.scope(Provider::ReadTree),
            Self::WriteTree(t) => t.scope(Provider::WriteTree),
        }
    }
}

struct State {
    ledger: DirectoryBook,
    active: Option<(i64, Arc<Stop>)>,
}
/// One provider and principal per private ledger. Only one in-flight call.
/// Revocation remains available to a different thread while a call is running.
pub struct Book {
    provider: Provider,
    state: Mutex<State>,
    idle: Condvar,
}
impl Book {
    pub fn create(path: &Path, principal: &str, provider: Provider) -> io::Result<Self> {
        Ok(Self::new(
            provider,
            DirectoryBook::create_for(path, principal, Some(provider.name().into()))?,
        ))
    }
    pub fn recover(path: &Path, principal: &str, provider: Provider) -> io::Result<Self> {
        Ok(Self::new(
            provider,
            DirectoryBook::recover_for(path, principal, Some(provider.name().into()))?,
        ))
    }
    fn new(provider: Provider, ledger: DirectoryBook) -> Self {
        Self {
            provider,
            state: Mutex::new(State {
                ledger,
                active: None,
            }),
            idle: Condvar::new(),
        }
    }
    fn lock(&self) -> io::Result<MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| deny())
    }
    fn validate(&self, s: &Subject<'_>) -> io::Result<()> {
        if !s.verified
            || s.sensitive
            || s.delegated
            || s.preview
            || s.policy_version < 1
            || s.generation < 1
            || ![s.principal, s.publisher, s.app, s.version, s.purpose]
                .into_iter()
                .all(valid)
            || self.lock()?.ledger.state.principal != s.principal
        {
            return Err(deny());
        }
        Ok(())
    }
    fn time(&self, b: &DirectoryBook, scope: &Scope) -> io::Result<i64> {
        let t = now()?;
        if self.provider != scope.provider || b.failed || t < b.state.clock {
            return Err(deny());
        }
        Ok(t)
    }
    /// For Permissions.latest. Do not fall back to older approvals.
    pub fn binding(&self, s: &Subject<'_>, a: &Action<'_>) -> io::Result<Value> {
        self.validate(s)?;
        let scope = a.scope()?;
        self.time(&self.lock()?.ledger, &scope)?;
        Ok(scope.binding(s))
    }
    pub fn offer(&self, s: &Subject<'_>, a: &Action<'_>, expires: i64) -> io::Result<Offer> {
        self.validate(s)?;
        let scope = a.scope()?;
        let state = self.lock()?;
        let b = &state.ledger;
        if self.time(b, &scope)? >= expires || b.state.items.len() >= 128 {
            return Err(deny());
        }
        b.make_offer(scope.binding(s), &scope.display, expires)
    }
    pub fn approve(&self, offer: Offer, s: &Subject<'_>, a: &Action<'_>) -> io::Result<i64> {
        self.validate(s)?;
        let scope = a.scope()?;
        let mut state = self.lock()?;
        let b = &mut state.ledger;
        if b.state.items.len() >= 128
            || offer.serial != b.state.items.len() as i64 + 1
            || scope.display != offer.path
            || scope.binding(s) != offer.binding
        {
            return Err(deny());
        }
        let t = self.time(b, &scope)?;
        b.record(offer, t)
    }
    fn check(&self, b: &DirectoryBook, n: i64, s: &Subject<'_>, scope: &Scope) -> io::Result<i64> {
        let index = b.index(n)?;
        let d = &b.state.items[index];
        if b.state.items[index + 1..]
            .iter()
            .any(|later| later.binding == d.binding)
        {
            return Err(deny());
        }
        let t = self.time(b, scope)?;
        if d.withdrawn.is_some() || t < d.issued || t >= d.expires || d.binding != scope.binding(s)
        {
            return Err(deny());
        }
        Ok(t)
    }
    pub fn proof(&self, n: i64, s: &Subject<'_>, a: &Action<'_>) -> io::Result<Value> {
        self.validate(s)?;
        let scope = a.scope()?;
        self.check(&self.lock()?.ledger, n, s, &scope)?;
        Ok(evidence(&scope.binding(s), n))
    }
    fn enter(&self, n: i64, s: &Subject<'_>, scope: &Scope) -> io::Result<Flight<'_>> {
        let mut state = self.lock()?;
        if state.active.is_some() {
            return Err(ErrorKind::WouldBlock.into());
        }
        let b = &mut state.ledger;
        b.state.clock = self.check(b, n, s, scope)?;
        b.store()?;
        self.check(b, n, s, scope)?;
        let stop = Arc::new(Stop::default());
        state.active = Some((n, stop.clone()));
        Ok(Flight { book: self, stop })
    }
    pub fn withdraw(&self, n: i64) -> io::Result<()> {
        let mut state = self.lock()?;
        if let Some((serial, stop)) = &state.active {
            if *serial == n {
                stop.now()
            }
        }
        state.ledger.withdraw(n)
    }
    /// After withdraw, wait for the actual call to leave. Never infer this
    /// from a cancellation request, a timeout, or a failed wait for a child.
    pub fn drain(&self, n: i64, wait: Duration) -> io::Result<bool> {
        let state = self.lock()?;
        if state.ledger.state.items[state.ledger.index(n)?]
            .withdrawn
            .is_none()
        {
            return Err(deny());
        }
        let (state, _) = self
            .idle
            .wait_timeout_while(state, wait, |st| {
                st.active.as_ref().is_some_and(|(i, _)| *i == n)
            })
            .map_err(|_| deny())?;
        if state.ledger.failed {
            return Err(deny());
        }
        Ok(!state.active.as_ref().is_some_and(|(i, _)| *i == n))
    }
}
struct Flight<'a> {
    book: &'a Book,
    stop: Arc<Stop>,
}
impl Drop for Flight<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.book.lock() {
            if std::thread::panicking() {
                state.ledger.failed = true
            }
            state.active = None;
            self.book.idle.notify_all();
        }
    }
}
