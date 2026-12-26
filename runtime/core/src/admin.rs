//! Narrow, host-selected administration views. No caller-provided queries.
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, ErrorKind, Read, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex,
    },
};
mod local;
pub use local::*;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Source {
    Service,
    Process,
    Registry,
    KnownFolder,
    EventLog,
    Counter,
    Xdg,
    Proc,
    Sysfs,
    Journal,
    Cgroup,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Target {
    pub source: Source,
    pub object: i64,
    pub generation: i64,
}
#[derive(Clone, Copy, Debug)]
pub enum Status {
    Starting,
    Running,
    Stopping,
    Stopped,
    Failed,
    Unknown,
}
#[derive(Clone, Copy, Debug, Default)]
pub enum Limit {
    #[default]
    Unknown,
    Unlimited,
    Finite(u64),
}
impl Limit {
    pub fn intersect(self, other: Self) -> Self {
        use Limit::*;
        match (self, other) {
            (Finite(0), _) | (_, Finite(0)) => Finite(0),
            (Unknown, _) | (_, Unknown) => Unknown,
            (Unlimited, n) | (n, Unlimited) => n,
            (Finite(a), Finite(b)) => Finite(a.min(b)),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub status: Status,
    pub memory: Option<u64>,
    pub memory_limit: Limit,
    pub cpu: Limit,
    pub processes: Option<u64>,
    pub process_limit: Limit,
}
impl Default for Metrics {
    fn default() -> Self {
        Self {
            status: Status::Unknown,
            memory: None,
            memory_limit: Limit::Unknown,
            cpu: Limit::Unknown,
            processes: None,
            process_limit: Limit::Unknown,
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize)]
pub enum Activity {
    Startup,
    Shutdown,
    Access,
    Quota,
    Update,
    Crash,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Event {
    pub sequence: i64,
    pub trace: i64,
    pub location: Option<i64>,
    pub activity: Activity,
    pub code: Option<i64>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Value {
    Setting(Vec<u8>),
    Permission(i64),
    Attribute(i64),
    Version(i64),
}
impl Value {
    fn valid(&self, s: Source) -> bool {
        use Source::*;
        match self {
            Value::Setting(data) => data.len() <= 65536 && matches!(s, Registry | Xdg | Service),
            Value::Permission(n) => *n > 0 && matches!(s, Registry | Xdg | Service | KnownFolder),
            Value::Attribute(n) => *n >= 0 && matches!(s, Xdg | KnownFolder),
            Value::Version(n) => *n > 0 && s == Service,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct State {
    pub target: Target,
    pub revision: i64,
    pub value: Value,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Change {
    pub operation: i64,
    pub before: State,
    pub desired: Value,
    pub undo_of: Option<i64>,
}
fn denied() -> io::Error {
    ErrorKind::PermissionDenied.into()
}
fn invalid() -> io::Error {
    ErrorKind::InvalidData.into()
}
fn unsupported() -> io::Error {
    ErrorKind::Unsupported.into()
}
/// Only nonsecret fields may be exposed. Backends pin the real object, check
/// its identity on each operation and independently enforce native policy.
pub trait Backend: Send + Sync {
    fn source(&self) -> Source;
    fn metrics(&self) -> io::Result<Metrics> {
        Err(unsupported())
    }
    fn state(&self) -> io::Result<(i64, Value)> {
        Err(unsupported())
    }
    /// Persist exactly one authorized transition, checking the previous revision
    /// and value under the same native lock. Version changes must use Launcher.
    fn commit(&self, _: &Change) -> io::Result<()> {
        Err(unsupported())
    }
}
fn id() -> io::Result<i64> {
    let mut x = [0u8; 8];
    getrandom::fill(&mut x).map_err(|_| invalid())?;
    Ok((i64::from_ne_bytes(x) & i64::MAX).max(1))
}
#[derive(Default)]
struct Log {
    entries: VecDeque<Event>,
    through: i64,
}
pub struct View {
    pub(crate) target: Target,
    pub(crate) account: i64,
    backend: Arc<dyn Backend>,
    log: Mutex<Log>,
    grants: AtomicU8,
    pub(crate) owners: [std::sync::OnceLock<crate::runtime::StrandId>; 3],
}
impl View {
    pub fn new(object: i64, account: i64, backend: Arc<dyn Backend>) -> io::Result<Arc<Self>> {
        let source = backend.source();
        #[cfg(windows)]
        if matches!(
            source,
            Source::Xdg | Source::Proc | Source::Sysfs | Source::Journal | Source::Cgroup
        ) {
            return Err(unsupported());
        }
        #[cfg(target_os = "linux")]
        if matches!(
            source,
            Source::Registry | Source::KnownFolder | Source::EventLog | Source::Counter
        ) {
            return Err(unsupported());
        }
        if object <= 0 || account <= 0 {
            return Err(denied());
        }
        Ok(Arc::new(Self {
            target: Target {
                source,
                object,
                generation: id()?,
            },
            account,
            backend,
            log: Mutex::default(),
            grants: AtomicU8::new(0),
            owners: Default::default(),
        }))
    }
    pub fn target(&self) -> Target {
        self.target
    }
    pub(crate) fn claim(&self, n: u8) -> bool {
        self.grants.fetch_or(n, Ordering::AcqRel) & n == 0
    }
    pub fn sample(&self) -> io::Result<Metrics> {
        self.backend.metrics()
    }
    pub fn read(&self) -> io::Result<State> {
        let (revision, value) = self.backend.state()?;
        if revision < 0 || !value.valid(self.target.source) {
            return Err(invalid());
        }
        Ok(State {
            target: self.target,
            revision,
            value,
        })
    }
    /// Host-only, after source and activity filtering. No message or path field.
    pub fn publish(
        &self,
        trace: i64,
        location: Option<i64>,
        activity: Activity,
        code: Option<i64>,
    ) -> io::Result<i64> {
        if trace <= 0 || location.is_some_and(|v| v <= 0) {
            return Err(invalid());
        }
        let mut log = self.log.lock().map_err(|_| invalid())?;
        let sequence = log.through.checked_add(1).ok_or_else(invalid)?;
        if log.entries.len() == 1024 {
            log.entries.pop_front();
        }
        log.entries.push_back(Event {
            sequence,
            trace,
            location,
            activity,
            code,
        });
        log.through = sequence;
        Ok(sequence)
    }
    pub fn events(&self, target: Target, through: i64, limit: usize) -> io::Result<Vec<Event>> {
        if target != self.target || through < 0 || !(1..=128).contains(&limit) {
            return Err(denied());
        }
        let log = self.log.lock().map_err(|_| invalid())?;
        if through > log.through || through < log.through - log.entries.len() as i64 {
            return Err(invalid());
        }
        Ok(log
            .entries
            .iter()
            .filter(|e| e.sequence > through)
            .take(limit)
            .copied()
            .collect())
    }
}

/// The private directory is dedicated to one authenticated actor. Sharing its
/// lock across all targets prevents reuse of an operation on another target.
pub struct Ledger {
    root: PathBuf,
    _lock: File,
    serial: Mutex<()>,
}
fn plain(path: &std::path::Path, dir: bool) -> io::Result<()> {
    let m = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(denied());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if !dir && m.nlink() != 1 {
            return Err(denied());
        }
    }
    if (dir && !m.is_dir()) || (!dir && !m.is_file()) {
        return Err(denied());
    }
    Ok(())
}
fn durable(path: &std::path::Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = File::create_new(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    #[cfg(unix)]
    File::open(path.parent().ok_or_else(invalid)?)?.sync_all()?;
    Ok(())
}
impl Ledger {
    /// The directory is private to the actor. An incomplete record must
    /// never turn into authorization to retry an external effect.
    pub(crate) fn print_intent(
        &self,
        generation: i64,
        operation: i64,
        submit: Option<&str>,
        cancel: bool,
    ) -> io::Result<bool> {
        if generation <= 0 || operation <= 0 {
            return Err(denied());
        }
        let _guard = self.serial.lock().map_err(|_| invalid())?;
        let path = self.root.join(format!("print-{generation}-{operation}"));
        if !path.try_exists()? {
            let digest = submit.ok_or(ErrorKind::NotFound)?;
            durable(&path, digest.as_bytes())?;
            return Ok(true);
        }
        plain(&path, false)?;
        let mut data = Vec::new();
        File::open(path)?.take(65).read_to_end(&mut data)?;
        if data.len() != 64 || !data.iter().all(u8::is_ascii_hexdigit) {
            return Err(invalid());
        }
        if submit.is_some_and(|digest| data != digest.as_bytes()) {
            return Err(denied());
        }
        if cancel {
            let mark = self
                .root
                .join(format!("print-cancel-{generation}-{operation}"));
            if !mark.try_exists()? {
                durable(&mark, b"cancel")?;
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub fn open(root: PathBuf) -> io::Result<Arc<Self>> {
        if !root.is_absolute() {
            return Err(denied());
        }
        for dir in root.ancestors() {
            plain(dir, true)?;
        }
        let path = root.join("maintenance.lock");
        if path.try_exists()? {
            plain(&path, false)?;
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        lock.try_lock()?;
        Ok(Arc::new(Self {
            root,
            _lock: lock,
            serial: Mutex::new(()),
        }))
    }
    fn load(&self, operation: i64) -> io::Result<Option<Change>> {
        if operation <= 0 {
            return Err(denied());
        }
        let path = self.root.join(format!("confirmed-{operation}"));
        if !path.try_exists()? {
            return Ok(None);
        }
        plain(&path, false)?;
        let mut data = Vec::new();
        File::open(path)?.take(600001).read_to_end(&mut data)?;
        if data.len() > 600000 {
            return Err(invalid());
        }
        let c: Change = serde_json::from_slice(&data).map_err(|_| invalid())?;
        if c.operation != operation {
            return Err(invalid());
        }
        Ok(Some(c))
    }
}
pub struct Maintenance {
    pub view: Arc<View>,
    pub ledger: Arc<Ledger>,
    pub approved: Arc<dyn Fn(&Change) -> bool + Send + Sync>,
}
impl Maintenance {
    pub fn receipt(&self, operation: i64) -> io::Result<Option<Change>> {
        let _lock = self.ledger.serial.lock().map_err(|_| invalid())?;
        let c = self.ledger.load(operation)?;
        if c.as_ref()
            .is_some_and(|c| c.before.target != self.view.target)
        {
            return Err(denied());
        }
        Ok(c)
    }
    pub(crate) fn commit(&self, c: &Change, stop: &dyn Fn() -> bool) -> io::Result<()> {
        let _lock = self.ledger.serial.lock().map_err(|_| invalid())?;
        if c.before.target != self.view.target || c.operation <= 0 || stop() {
            return Err(denied());
        }
        if let Some(done) = self.ledger.load(c.operation)? {
            return if &done == c { Ok(()) } else { Err(denied()) };
        }
        if c.before.revision == i64::MAX
            || !c.desired.valid(c.before.target.source)
            || std::mem::discriminant(&c.before.value) != std::mem::discriminant(&c.desired)
            || c.before.value == c.desired
            || self.view.read()? != c.before
        {
            return Err(denied());
        }
        if let Some(n) = c.undo_of {
            let old = self.ledger.load(n)?.ok_or_else(denied)?;
            if n == c.operation
                || old.undo_of.is_some()
                || old.before.target != c.before.target
                || old.before.revision.checked_add(1) != Some(c.before.revision)
                || old.desired != c.before.value
                || old.before.value != c.desired
            {
                return Err(denied());
            }
        }
        if !(self.approved)(c) || stop() {
            return Err(denied());
        }
        let bytes = serde_json::to_vec(c)?;
        let intent = self.ledger.root.join(format!("intent-{}", c.operation));
        durable(&intent, &bytes)?;
        if stop() {
            return Err(denied());
        }
        self.view.backend.commit(c)?;
        let after = self.view.read()?;
        if after.value != c.desired || after.revision != c.before.revision + 1 {
            return Err(invalid());
        }
        durable(
            &self.ledger.root.join(format!("confirmed-{}", c.operation)),
            &bytes,
        )
    }
}
pub struct Diagnostics {
    pub(crate) view: Arc<View>,
    limit: usize,
    reports: Mutex<std::collections::BTreeMap<i64, Vec<u8>>>,
}
impl Diagnostics {
    pub fn new(view: Arc<View>, limit: usize) -> io::Result<Arc<Self>> {
        if !(1..=65536).contains(&limit) {
            return Err(denied());
        }
        Ok(Arc::new(Self {
            view,
            limit,
            reports: Mutex::default(),
        }))
    }
    pub fn take(&self, id: i64) -> Option<Vec<u8>> {
        self.reports.lock().ok()?.remove(&id)
    }
    pub(crate) fn collect(&self, target: Target, trace: i64, max: usize) -> io::Result<i64> {
        if trace <= 0 || max == 0 || max > self.limit || target != self.view.target {
            return Err(denied());
        }
        let log = self.view.log.lock().map_err(|_| invalid())?;
        let rows = log
            .entries
            .iter()
            .filter(|r| r.trace == trace)
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return Err(denied());
        }
        let bytes = serde_json::to_vec(&rows)?;
        if bytes.len() > max {
            return Err(ErrorKind::FileTooLarge.into());
        }
        let mut reports = self.reports.lock().map_err(|_| invalid())?;
        let n = id()?;
        if reports.len() >= 64 || reports.contains_key(&n) {
            return Err(ErrorKind::WouldBlock.into());
        }
        reports.insert(n, bytes);
        Ok(n)
    }
}
