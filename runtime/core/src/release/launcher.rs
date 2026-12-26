//! A single durable head binds slot, configuration, proposal and revision.
//! The host owns the installation root, approval UI and service supervisor.
use super::*;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub operation: String,
    pub product: String,
    pub previous: u8,
    pub candidate: u8,
    pub from_version: String,
    pub to_version: String,
    pub digest: Digest,
    pub permissions: Digest,
    pub config: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Offered,
    Confirmed,
    Staged,
    Saved,
    Migrated,
    Activated,
    Healthy,
    Committed,
    Restored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Pending,
    Passed,
    Failed,
}

#[derive(Clone, Debug)]
pub struct Evidence {
    pub approved: bool,
    pub trusted: bool,
    pub consistent: bool,
    pub health: Health,
    pub failed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub proposal: Proposal,
    pub revision: i64,
    pub phase: Phase,
    pub active: u8,
    pub config: i64,
    pub snapshot: Option<i64>,
    pub staged_config: Option<i64>,
}
#[derive(Clone, Debug)]
pub struct Launch {
    pub path: PathBuf,
    pub config: PathBuf,
    pub version: String,
    pub slot: u8,
}
/// Callbacks run under the installation lock. Do not re-enter. A supervisor
/// must bind observations to this exact operation and launch identity.
pub trait Supervisor: Send + Sync {
    fn approved(&self, p: &Proposal) -> bool;
    fn trusted(&self, p: &Proposal) -> bool;
    fn rollback_allowed(&self, p: &Proposal) -> bool;
    fn convert(&self, p: &Proposal, snapshot: &[u8]) -> Result<Vec<u8>>;
    /// Stop old authority and switch the managed service or foreground worker.
    fn switch(&self, p: &Proposal, launch: &Launch, restoring: bool) -> Result<()>;
    fn health(&self, p: &Proposal) -> Result<Health>;
    fn stop(&self, current: &Launch) -> Result<()>;
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Version {
    slot: u8,
    version: String,
    package: Digest,
    config: i64,
    content: Digest,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    revision: i64,
    base: Version,
    update: Option<State>,
    candidate: Option<Version>,
    deadline: u64,
    switching: bool,
    failed: bool,
    removed: bool,
}
impl Head {
    fn current(&self) -> Result<&Version> {
        if self
            .update
            .as_ref()
            .is_some_and(|s| s.active != self.base.slot)
        {
            self.candidate.as_ref().context("missing active version")
        } else {
            Ok(&self.base)
        }
    }
}
pub struct Launcher {
    root: PathBuf,
    policy: Policy,
    supervisor: Arc<dyn Supervisor>,
    timeout: Duration,
    _lock: File,
    serial: Mutex<()>,
}
fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}
fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>> {
    regular(path, false)?;
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "launcher size limit");
    Ok(bytes)
}
fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = File::create_new(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}
fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    #[cfg(windows)]
    let _ = dir;
    Ok(())
}
fn key(hash: Digest) -> String {
    hash.iter().map(|v| format!("{v:02x}")).collect()
}
const CONFIG: usize = 4 << 20;
impl Launcher {
    /// Root must already exist and be private to the trusted launcher.
    pub fn open(
        root: PathBuf,
        policy: Policy,
        supervisor: Arc<dyn Supervisor>,
        timeout: Duration,
    ) -> Result<Self> {
        clean_parent(&root)?;
        ensure!(
            timeout.as_millis() > 0
                && timeout <= Duration::from_secs(3600)
                && policy.target == Platform::host()
                && policy.bundle == Bundle::Application,
            "invalid installation policy"
        );
        let lock = root.join("lock");
        if lock.try_exists()? {
            regular(&lock, false)?;
        }
        let guard = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock)?;
        guard.try_lock()?;
        Ok(Self {
            root,
            policy,
            supervisor,
            timeout,
            _lock: guard,
            serial: Mutex::new(()),
        })
    }
    fn head(&self) -> Result<Head> {
        let h: Head = serde_json::from_slice(&read_file(&self.root.join("head"), 65536)?)?;
        ensure!(
            !h.removed && h.revision > 0 && h.base.slot < 2 && h.base.config > 0,
            "disabled or inconsistent launcher"
        );
        if let Some(s) = &h.update {
            let p = &s.proposal;
            ensure!(
                s.revision == h.revision
                    && p.config == h.base.config
                    && p.product == self.policy.product
                    && p.previous == h.base.slot
                    && p.candidate == 1 - p.previous
                    && p.from_version == h.base.version,
                "inconsistent proposal"
            );
            let active = h.current()?;
            let converted = matches!(
                s.phase,
                Phase::Migrated | Phase::Activated | Phase::Healthy | Phase::Committed
            );
            ensure!(
                s.snapshot == (converted || s.phase == Phase::Saved).then_some(p.config)
                    && converted == h.candidate.is_some()
                    && s.staged_config == h.candidate.as_ref().map(|v| v.config)
                    && h.candidate.as_ref().is_none_or(|v| v.config > p.config
                        && v.slot == p.candidate
                        && v.package == p.digest
                        && v.version == p.to_version),
                "inconsistent staged version"
            );
            let marker = self
                .root
                .join(format!("op-{}", key(digest(p.operation.as_bytes())?)));
            ensure!(
                read_file(&marker, 65536)? == serde_json::to_vec(p)?,
                "proposal receipt mismatch"
            );
            ensure!(
                s.active == active.slot
                    && s.config == active.config
                    && matches!(
                        s.phase,
                        Phase::Activated | Phase::Healthy | Phase::Committed
                    ) == (s.active == p.candidate),
                "inconsistent active slot"
            );
        }
        Ok(h)
    }
    fn publish(&self, h: &Head) -> Result<()> {
        // Archive the previous durable state before replacing the head.
        // The digest distinguishes switch intent from completion at one revision.
        let head = self.root.join("head");
        if head.try_exists()? {
            let bytes = read_file(&head, 65536)?;
            let prior: Head = serde_json::from_slice(&bytes)?;
            let log = self.root.join(format!(
                "history-{}-{}",
                prior.revision,
                key(digest(&bytes)?)
            ));
            persist_copy(&log, &bytes)?;
        }
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|_| anyhow::anyhow!("no entropy"))?;
        let path = self
            .root
            .join(format!("next-{:032x}", u128::from_le_bytes(nonce)));
        write_new(&path, &serde_json::to_vec(h)?)?;
        fs::rename(path, head)?;
        sync_dir(&self.root)
    }
    fn config(&self, n: i64) -> PathBuf {
        self.root.join(format!("config-{n}"))
    }
    fn package(&self, d: Digest) -> PathBuf {
        self.root.join(format!("pkg-{}", key(d)))
    }
    fn slot(&self, slot: u8, d: Digest) -> PathBuf {
        self.root.join(format!("slot-{slot}-{}", key(d)))
    }
    fn archive(&self, d: Digest) -> Result<Vec<u8>> {
        let data = read_file(&self.package(d), MAX + HEADER + 128)?;
        ensure!(digest(&data)? == d, "candidate package changed");
        Ok(data)
    }
    fn launch(&self, v: &Version) -> Result<Launch> {
        let bytes = self.archive(v.package)?;
        let verified = verify(&bytes, &self.policy)?;
        ensure!(verified.manifest().version == v.version, "version mismatch");
        let path = verified.preflight(&self.slot(v.slot, v.package))?;
        let config = self.config(v.config);
        ensure!(
            digest(&read_file(&config, CONFIG)?)? == v.content,
            "configuration changed"
        );
        Ok(Launch {
            path,
            config,
            version: v.version.clone(),
            slot: v.slot,
        })
    }
    pub fn current(&self) -> Result<Launch> {
        let _guard = self
            .serial
            .lock()
            .map_err(|_| anyhow::anyhow!("launcher busy"))?;
        let h = self.head()?;
        ensure!(!h.switching && !h.failed, "service transition unresolved");
        self.launch(h.current()?)
    }
    fn retain(&self, data: &[u8]) -> Result<Digest> {
        let d = digest(data)?;
        let path = self.package(d);
        if path.try_exists()? {
            self.archive(d)?;
        } else {
            write_new(&path, data)?;
        }
        Ok(d)
    }
    pub fn install(&self, package: &[u8], config: &[u8]) -> Result<Launch> {
        let _guard = self
            .serial
            .lock()
            .map_err(|_| anyhow::anyhow!("launcher busy"))?;
        ensure!(
            !self.root.join("head").try_exists()? && config.len() <= CONFIG,
            "already initialized or config too large"
        );
        let v = verify(package, &self.policy)?;
        let id = self.retain(package)?;
        v.stage(&self.slot(0, id))?;
        write_new(&self.config(1), config)?;
        let h = Head {
            revision: 1,
            base: Version {
                slot: 0,
                version: v.manifest().version.clone(),
                package: id,
                config: 1,
                content: digest(config)?,
            },
            update: None,
            candidate: None,
            deadline: 0,
            switching: false,
            failed: false,
            removed: false,
        };
        let launch = self.launch(&h.base)?;
        self.publish(&h)?;
        Ok(launch)
    }
    /// Host-only: the consent channel must present this exact proposal.
    pub fn offer(&self, operation: &str, package: &[u8], permissions: Digest) -> Result<Proposal> {
        let _guard = self
            .serial
            .lock()
            .map_err(|_| anyhow::anyhow!("launcher busy"))?;
        let mut h = self.head()?;
        ensure!(
            !h.switching
                && !h.failed
                && h.update
                    .as_ref()
                    .is_none_or(|s| matches!(s.phase, Phase::Restored | Phase::Committed)),
            "previous update unresolved"
        );
        ensure!(
            !operation.trim().is_empty() && operation.len() <= 256,
            "invalid operation"
        );
        let mut old = h.current()?.clone();
        // Accept later user edits only when starting an entirely new proposal.
        old.content = digest(&read_file(&self.config(old.config), CONFIG)?)?;
        self.launch(&old)?;
        let verified = verify(package, &self.policy)?;
        ensure!(verified.manifest().version != old.version, "same version");
        let p = Proposal {
            operation: operation.into(),
            product: self.policy.product.clone(),
            previous: old.slot,
            candidate: 1 - old.slot,
            from_version: old.version.clone(),
            to_version: verified.manifest().version.clone(),
            digest: self.retain(package)?,
            permissions,
            config: old.config,
        };
        let marker = self
            .root
            .join(format!("op-{}", key(digest(operation.as_bytes())?)));
        write_new(&marker, &serde_json::to_vec(&p)?)?;
        h.revision = h.revision.checked_add(1).context("revision overflow")?;
        h.base = old;
        h.candidate = None;
        h.update = Some(State {
            proposal: p.clone(),
            phase: Phase::Offered,
            revision: h.revision,
            active: p.previous,
            config: p.config,
            snapshot: None,
            staged_config: None,
        });
        self.publish(&h)?;
        Ok(p)
    }
    pub fn read(&self, operation: &str) -> Result<State> {
        let _guard = self
            .serial
            .lock()
            .map_err(|_| anyhow::anyhow!("launcher busy"))?;
        self.head()?
            .update
            .filter(|s| s.proposal.operation == operation)
            .context("unknown operation")
    }
    fn observe(&self, h: &Head, p: &Proposal, revision: i64) -> Result<Evidence> {
        let s = h.update.as_ref().context("no offer")?;
        ensure!(&s.proposal == p && s.revision == revision, "stale proposal");
        let mut consistent = self.launch(&h.base).is_ok();
        if h.switching && s.phase == Phase::Restored {
            consistent = false;
        }
        if let Some(v) = &h.candidate {
            consistent &= read_file(&self.config(v.config), CONFIG)
                .and_then(|bytes| digest(&bytes))
                .is_ok_and(|d| d == v.content);
        }
        let staged = matches!(
            s.phase,
            Phase::Staged
                | Phase::Saved
                | Phase::Migrated
                | Phase::Activated
                | Phase::Healthy
                | Phase::Committed
        );
        let valid = (|| -> Result<()> {
            let data = self.archive(p.digest)?;
            let v = verify(&data, &self.policy)?;
            ensure!(v.manifest().version == p.to_version, "unexpected candidate");
            if staged {
                v.preflight(&self.slot(p.candidate, p.digest))?;
            }
            Ok(())
        })()
        .is_ok();
        let health = if matches!(s.phase, Phase::Activated | Phase::Healthy) {
            if h.failed || h.switching || now()? >= h.deadline {
                Health::Failed
            } else {
                let status = self.supervisor.health(p)?;
                if now()? >= h.deadline {
                    Health::Failed
                } else {
                    status
                }
            }
        } else {
            Health::Pending
        };
        Ok(Evidence {
            approved: self.supervisor.approved(p),
            trusted: valid && self.supervisor.trusted(p),
            consistent,
            health,
            failed: h.failed || h.switching,
        })
    }
    pub fn evidence(&self, p: &Proposal, revision: i64) -> Result<Evidence> {
        let _guard = self
            .serial
            .lock()
            .map_err(|_| anyhow::anyhow!("launcher busy"))?;
        self.observe(&self.head()?, p, revision)
    }
    pub fn advance(&self, p: &Proposal, revision: i64, action: Action) -> Result<State> {
        self.advance_checked(p, revision, action, &|| false)
    }
    pub(crate) fn advance_checked(
        &self,
        p: &Proposal,
        revision: i64,
        action: Action,
        stopped: &dyn Fn() -> bool,
    ) -> Result<State> {
        let _guard = self
            .serial
            .lock()
            .map_err(|_| anyhow::anyhow!("launcher busy"))?;
        let mut h = self.head()?;
        ensure!(!stopped(), "cancelled");
        let ev = self.observe(&h, p, revision)?;
        ensure!(ev.consistent, "configuration or activation changed");
        let mut s = h.update.take().context("no update")?;
        let next = revision.checked_add(1).context("revision overflow")?;
        let active = s.active == p.candidate;
        let failed = ev.failed
            || !ev.trusted
            || !ev.approved
            || ev.health == Health::Failed
            || (s.phase == Phase::Healthy && ev.health != Health::Passed);
        let undo = matches!(action, Action::Restore | Action::Discard);
        if undo {
            ensure!(
                s.phase != Phase::Restored
                    && (action == Action::Restore) == active
                    && self.supervisor.rollback_allowed(p),
                "rollback denied"
            );
        } else {
            ensure!(!failed, "untrusted update");
        }
        let mut switch = None;
        s.phase = match (s.phase, action) {
            (Phase::Offered, Action::Confirm) => Phase::Confirmed,
            (Phase::Confirmed, Action::Stage) => {
                let data = self.archive(p.digest)?;
                let v = verify(&data, &self.policy)?;
                let dir = self.slot(p.candidate, p.digest);
                if dir.try_exists()? {
                    v.preflight(&dir)?;
                } else {
                    v.stage(&dir)?;
                }
                Phase::Staged
            }
            (Phase::Staged, Action::Backup) => {
                let content = read_file(&self.config(p.config), CONFIG)?;
                ensure!(digest(&content)? == h.base.content, "configuration changed");
                persist_copy(&self.root.join(format!("snapshot-{revision}")), &content)?;
                s.snapshot = Some(p.config);
                Phase::Saved
            }
            (Phase::Saved, Action::Convert) => {
                let snapshot = read_file(
                    &self.root.join(format!("snapshot-{}", revision - 1)),
                    CONFIG,
                )?;
                ensure!(digest(&snapshot)? == h.base.content, "snapshot mismatch");
                let config = self.supervisor.convert(p, &snapshot)?;
                ensure!(config.len() <= CONFIG, "configuration too large");
                persist_copy(&self.config(next), &config)?;
                s.staged_config = Some(next);
                h.candidate = Some(Version {
                    slot: p.candidate,
                    version: p.to_version.clone(),
                    package: p.digest,
                    config: next,
                    content: digest(&config)?,
                });
                Phase::Migrated
            }
            (Phase::Migrated, Action::Switch) => {
                let v = h
                    .candidate
                    .as_ref()
                    .context("missing staged configuration")?;
                switch = Some(self.launch(v)?);
                s.config = v.config;
                s.active = v.slot;
                h.deadline = now()?
                    .checked_add(self.timeout.as_millis() as u64)
                    .context("deadline overflow")?;
                Phase::Activated
            }
            (Phase::Activated, Action::MarkHealthy) if ev.health == Health::Passed => {
                Phase::Healthy
            }
            (Phase::Healthy, Action::Commit) if ev.health == Health::Passed => Phase::Committed,
            (_, Action::Restore | Action::Discard) => {
                if active {
                    switch = Some(self.launch(&h.base)?);
                }
                s.config = p.config;
                s.active = p.previous;
                s.snapshot = None;
                s.staged_config = None;
                h.candidate = None;
                h.failed = false;
                Phase::Restored
            }
            _ => bail!("incorrect update step"),
        };
        s.revision = next;
        h.revision = next;
        h.update = Some(s.clone());
        h.switching = switch.is_some();
        ensure!(!stopped(), "cancelled before publication");
        if !undo {
            ensure!(
                self.supervisor.approved(p) && self.supervisor.trusted(p),
                "approval expired"
            );
            if matches!(s.phase, Phase::Healthy | Phase::Committed) {
                ensure!(now()? < h.deadline, "health window expired");
            }
        }
        // Publish intent before calling a service manager. On interrupted activation
        // recovery can restore, but never repeats the candidate launch.
        self.publish(&h)?;
        if let Some(launch) = switch {
            let result = self
                .supervisor
                .switch(p, &launch, s.phase == Phase::Restored);
            if result.is_err() && s.phase == Phase::Restored {
                bail!("restore requires inspection")
            }
            h.failed = result.is_err();
            h.switching = false;
            self.publish(&h)?;
        }
        Ok(s)
    }
    /// Remove only exact, verified code trees from the launcher's private
    /// package store. No recursive removal; unregistered files stop cleanup.
    fn retire_code(&self) -> Result<()> {
        for item in fs::read_dir(&self.root)? {
            let item = item?;
            let name = item.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(hex) = name.strip_prefix("pkg-") else {
                continue;
            };
            if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            let path = item.path();
            let data = read_file(&path, MAX + HEADER + 128)?;
            let v = verify(&data, &self.policy)?;
            let hash = v.archive_digest();
            ensure!(path == self.package(hash), "unrecognized package");
            for slot in [0, 1] {
                let tree = self.slot(slot, hash);
                if !tree.try_exists()? {
                    continue;
                }
                v.preflight(&tree)?;
                let mut dirs = BTreeSet::new();
                for file in &v.manifest().files {
                    let entry = tree.join(&file.name);
                    regular(&entry, false)?;
                    fs::remove_file(&entry)?;
                    dirs.extend(
                        entry
                            .ancestors()
                            .skip(1)
                            .take_while(|p| *p != tree)
                            .map(Path::to_owned),
                    );
                }
                for dir in dirs.into_iter().rev() {
                    fs::remove_dir(dir)?;
                }
                fs::remove_dir(tree)?;
            }
            fs::remove_file(path)?;
        }
        sync_dir(&self.root)
    }
    /// Host-only removal. Keep configuration copies, receipts and user data.
    pub fn uninstall(&self) -> Result<()> {
        let _guard = self
            .serial
            .lock()
            .map_err(|_| anyhow::anyhow!("launcher busy"))?;
        let mut h = self.head()?;
        ensure!(
            !h.switching
                && !h.failed
                && h.update
                    .as_ref()
                    .is_none_or(|s| matches!(s.phase, Phase::Restored | Phase::Committed)),
            "resolve update before removal"
        );
        let launch = self.launch(h.current()?)?;
        self.supervisor.stop(&launch)?;
        h.removed = true;
        self.publish(&h)?;
        self.retire_code()
    }
}
fn persist_copy(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.try_exists()? {
        ensure!(read_file(path, CONFIG)? == bytes, "partial copy");
        Ok(())
    } else {
        write_new(path, bytes)
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Confirm,
    Stage,
    Backup,
    Convert,
    Switch,
    MarkHealthy,
    Commit,
    Restore,
    Discard,
}
