//! One host-owned slot. Metadata and values use separate stores. The host
//! supplies a private, durable file opened read/write; never accept an X path.
use super::{principal, Failure, Result};
use crate::Secret;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, Write},
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u32)]
pub enum Backend {
    Platform,
    External,
    Memory,
    RestrictedFile,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub subject: Vec<u8>,
    pub authority: String,
    pub instance: Vec<u8>,
    pub caller: Vec<u8>,
    pub target: String,
    pub purpose: String,
    pub grant: i64,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    pub slot: String,
    pub generation: i64,
    pub binding: Binding,
    pub backend: Backend,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub operation: String,
    pub prior: Reference,
    pub destination: Backend,
    pub rotate: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u32)]
pub enum Stage {
    Original,
    Copied,
    Verified,
    Switched,
    Restored,
    Uncertain,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Journal {
    pub change: Change,
    pub revision: i64,
    pub stage: Stage,
    pub candidate: Option<Reference>,
    pub current: Reference,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Stage,
    Verify,
    Switch,
    Restore,
    Discard,
}

/// Storage is dedicated to this slot. Implementations must reject overwrite
/// and must never prompt or silently unlock a collection.
pub trait Storage: Send + Sync {
    fn read(&self, reference: &Reference) -> Result<Secret>;
    fn create(&self, reference: &Reference, secret: &Secret) -> Result<()>;
    fn discard(&self, reference: &Reference) -> Result<()>;
}
/// Only local rotations for which the old value remains usable are reversible.
pub trait Rotation: Send + Sync {
    fn candidate(&self, change: &Change) -> Result<Secret>;
    fn can_restore(&self, change: &Change) -> bool;
}
#[derive(Serialize, Deserialize)]
struct Record {
    initial: Reference,
    current: Reference,
    high: i64,
    changes: BTreeMap<String, Journal>,
    active: Option<String>,
}
struct State {
    record: Record,
    file: File,
    failed: bool,
}
const LIMIT: u64 = 4 * 1024 * 1024;
impl State {
    fn save(&mut self) -> Result<()> {
        self.failed = true;
        let bytes = serde_json::to_vec(&self.record).map_err(|_| Failure::Uncertain)?;
        if bytes.len() as u64 > LIMIT {
            return Err(Failure::Uncertain);
        }
        let f = &mut self.file;
        // Invalidate and flush before replacing. A torn update is never replayed.
        let mut write = || -> std::io::Result<()> {
            f.rewind()?;
            f.write_all(&0u64.to_le_bytes())?;
            f.sync_all()?;
            f.write_all(&bytes)?;
            f.set_len(bytes.len() as u64 + 8)?;
            f.sync_all()?;
            f.rewind()?;
            f.write_all(&(bytes.len() as u64).to_le_bytes())?;
            f.sync_all()
        };
        write().map_err(|_| Failure::Uncertain)?;
        self.failed = false;
        Ok(())
    }
}
pub struct Vault {
    stores: BTreeMap<Backend, Arc<dyn Storage>>,
    rotation: Option<Arc<dyn Rotation>>,
    state: Mutex<State>,
}
impl Vault {
    /// Initialize only a new file created exclusively by the trusted host.
    pub fn initialize(
        file: File,
        initial: Reference,
        stores: BTreeMap<Backend, Arc<dyn Storage>>,
        rotation: Option<Arc<dyn Rotation>>,
    ) -> Result<Self> {
        Self::load(file, initial, stores, rotation, true)
    }
    /// A truncated journal must never resurrect the initial generation.
    pub fn open(
        file: File,
        initial: Reference,
        stores: BTreeMap<Backend, Arc<dyn Storage>>,
        rotation: Option<Arc<dyn Rotation>>,
    ) -> Result<Self> {
        Self::load(file, initial, stores, rotation, false)
    }
    fn load(
        mut file: File,
        initial: Reference,
        stores: BTreeMap<Backend, Arc<dyn Storage>>,
        rotation: Option<Arc<dyn Rotation>>,
        create: bool,
    ) -> Result<Self> {
        let b = &initial.binding;
        if b.grant <= 0
            || b.caller.is_empty()
            || b.instance.is_empty()
            || b.purpose.trim().is_empty()
            || initial.generation <= 0
            || crate::check(&initial.slot, &b.target).ok().as_ref() != Some(&b.target)
        {
            return Err(Failure::Invalid);
        }
        Self::subject(b)?;
        file.try_lock().map_err(|_| Failure::Changed)?;
        let meta = file.metadata().map_err(|_| Failure::Unavailable)?;
        if !meta.is_file() {
            return Err(Failure::Invalid);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.mode() & 0o077 != 0
                || meta.nlink() != 1
                || meta.uid() != unsafe { libc::geteuid() }
            {
                return Err(Failure::Denied);
            }
        }
        if create != (meta.len() == 0) {
            return Err(if create {
                Failure::Changed
            } else {
                Failure::Uncertain
            });
        }
        let record = if create {
            Record {
                initial: initial.clone(),
                high: initial.generation,
                current: initial,
                active: None,
                changes: BTreeMap::new(),
            }
        } else {
            if meta.len() > LIMIT + 8 {
                return Err(Failure::Uncertain);
            }
            file.rewind().map_err(|_| Failure::Uncertain)?;
            let mut len = [0; 8];
            file.read_exact(&mut len).map_err(|_| Failure::Uncertain)?;
            if u64::from_le_bytes(len) != meta.len() - 8 {
                return Err(Failure::Uncertain);
            }
            let r: Record = serde_json::from_reader(&mut file).map_err(|_| Failure::Uncertain)?;
            if r.initial != initial
                || r.current.binding != initial.binding
                || r.current.slot != initial.slot
                || r.current.generation > r.high
            {
                return Err(Failure::Changed);
            }
            r
        };
        let mut state = State {
            record,
            file,
            failed: false,
        };
        if meta.len() == 0 {
            state.save()?
        }
        Ok(Self {
            stores,
            rotation,
            state: Mutex::new(state),
        })
    }
    fn subject(binding: &Binding) -> Result<()> {
        let p = principal()?;
        if p.subject != binding.subject || p.authority != binding.authority {
            return Err(Failure::Denied);
        }
        Ok(())
    }
    fn store(&self, k: Backend) -> Result<&dyn Storage> {
        self.stores
            .get(&k)
            .map(|s| s.as_ref())
            .ok_or(Failure::Unavailable)
    }
    fn state(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        let state = self.state.lock().map_err(|_| Failure::Uncertain)?;
        if state.failed {
            return Err(Failure::Uncertain);
        }
        Self::subject(&state.record.current.binding)?;
        Ok(state)
    }
    pub fn check(&self, r: &Reference) -> Result<()> {
        let s = self.state()?;
        if r.binding != s.record.current.binding || r.slot != s.record.current.slot {
            return Err(Failure::Denied);
        }
        if r != &s.record.current {
            return Err(Failure::Changed);
        }
        self.store(r.backend)?.read(r).map(drop)
    }
    pub fn inspect(&self, c: &Change) -> Result<Journal> {
        let mut s = self.state()?;
        let rec = &mut s.record;
        if let Some(j) = rec.changes.get(&c.operation) {
            if j.change != *c || j.current != rec.current {
                return Err(Failure::Changed);
            }
            return Ok(j.clone());
        }
        if c.operation.trim().is_empty()
            || c.operation.len() > 128
            || c.rotate != (c.destination == c.prior.backend)
        {
            return Err(Failure::Invalid);
        }
        if rec.current != c.prior {
            return Err(Failure::Changed);
        }
        if rec.active.is_some() || rec.changes.len() >= 512 {
            return Err(Failure::Changed);
        }
        self.store(c.prior.backend)?.read(&c.prior)?;
        self.store(c.destination)?;
        if c.rotate && self.rotation.is_none() {
            return Err(Failure::Denied);
        }
        let j = Journal {
            change: c.clone(),
            revision: 1,
            stage: Stage::Original,
            candidate: None,
            current: c.prior.clone(),
        };
        rec.changes.insert(c.operation.clone(), j.clone());
        s.save()?;
        Ok(j)
    }
    pub fn advance(&self, c: &Change, revision: i64, action: Action) -> Result<Journal> {
        let mut s = self.state()?;
        let mut j = s
            .record
            .changes
            .get(&c.operation)
            .ok_or(Failure::Missing)?
            .clone();
        if j.change != *c
            || j.revision != revision
            || j.current != s.record.current
            || s.record.active.as_ref().is_some_and(|a| a != &c.operation)
        {
            return Err(Failure::Changed);
        }
        let next = match (j.stage, action) {
            (Stage::Original, Action::Stage) => Stage::Copied,
            (Stage::Copied, Action::Verify) => Stage::Verified,
            (Stage::Verified, Action::Switch) => Stage::Switched,
            (Stage::Copied | Stage::Verified, Action::Discard)
            | (Stage::Switched, Action::Restore) => Stage::Restored,
            _ => return Err(Failure::Changed),
        };
        let old = &c.prior;
        let original = self.store(old.backend)?.read(old)?;
        let mut fresh = None;
        let mut value = None;
        match action {
            Action::Stage | Action::Restore => {
                if action == Action::Restore
                    && c.rotate
                    && !self.rotation.as_ref().is_some_and(|r| r.can_restore(c))
                {
                    return Err(Failure::Uncertain);
                }
                let generation = s.record.high.checked_add(1).ok_or(Failure::Invalid)?;
                let backend = if action == Action::Restore {
                    old.backend
                } else {
                    c.destination
                };
                let next_ref = Reference {
                    backend,
                    generation,
                    ..old.clone()
                };
                match self.store(backend)?.read(&next_ref) {
                    Ok(_) => return Err(Failure::Changed),
                    Err(Failure::Missing) => {}
                    Err(e) => return Err(e),
                }
                fresh = Some(next_ref);
                value = Some(if c.rotate && action == Action::Stage {
                    self.rotation
                        .as_ref()
                        .ok_or(Failure::Denied)?
                        .candidate(c)?
                } else {
                    original
                });
                s.record.high = generation;
            }
            Action::Verify | Action::Switch => {
                let r = j.candidate.as_ref().ok_or(Failure::Uncertain)?;
                let actual = self.store(r.backend)?.read(r)?;
                let expected = if c.rotate {
                    self.rotation
                        .as_ref()
                        .ok_or(Failure::Denied)?
                        .candidate(c)?
                } else {
                    original
                };
                if actual.expose() != expected.expose() {
                    return Err(Failure::Changed);
                }
            }
            Action::Discard => {}
        }
        j.revision = j.revision.checked_add(1).ok_or(Failure::Uncertain)?;
        s.record.active = Some(c.operation.clone());
        j.stage = Stage::Uncertain;
        s.record.changes.insert(c.operation.clone(), j.clone());
        s.save()?;
        if let (Some(r), Some(v)) = (fresh, value) {
            let store = self.store(r.backend)?;
            store.create(&r, &v).map_err(|_| Failure::Uncertain)?;
            if store.read(&r).map_err(|_| Failure::Uncertain)?.expose() != v.expose() {
                return Err(Failure::Uncertain);
            }
            if action == Action::Restore {
                j.current = r;
                j.candidate = None
            } else {
                j.candidate = Some(r)
            }
        } else if action == Action::Discard {
            let r = j.candidate.take().ok_or(Failure::Uncertain)?;
            self.store(r.backend)?
                .discard(&r)
                .map_err(|_| Failure::Uncertain)?;
        } else if action == Action::Switch {
            j.current = j.candidate.clone().ok_or(Failure::Uncertain)?;
        }
        j.stage = next;
        if matches!(next, Stage::Switched | Stage::Restored) {
            s.record.active = None;
        }
        s.record.current = j.current.clone();
        s.record.changes.insert(c.operation.clone(), j.clone());
        s.save()?;
        Ok(j)
    }
}
