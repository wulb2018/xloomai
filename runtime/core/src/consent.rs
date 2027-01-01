//! Trusted local authority for repeated, read-only std.os.Directory grants.
//! Never accept request fields, consent decisions or ledger paths from a page.
//! Hold one book per principal/provider in a host-protected private directory.
use crate::{sha256, Runtime};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{File, OpenOptions},
    io::{self, ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use x_files::objects::Root;
mod scoped;
pub use scoped::*;

fn deny() -> io::Error {
    ErrorKind::PermissionDenied.into()
}
fn invalid() -> io::Error {
    ErrorKind::InvalidData.into()
}
fn now() -> io::Result<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| deny())?
        .as_millis()
        .try_into()
        .map_err(|_| deny())
}

/// Host-verified facts. Use an immutable content identity when no publisher exists.
pub struct Request<'a> {
    pub principal: &'a str,
    pub app: &'a str,
    pub publisher: &'a str,
    pub purpose: &'a str,
    pub strand: &'a str,
    pub key: &'a str,
    pub directory: &'a Path,
    pub policy_version: i64,
    pub generation: i64,
    pub sensitive: bool,
    pub delegated: bool,
    pub preview: bool,
}

impl Request<'_> {
    fn resolve(&self) -> io::Result<(Root, Value)> {
        if self.preview
            || self.sensitive
            || self.delegated
            || self.policy_version < 1
            || self.generation < 1
            || [
                self.principal,
                self.app,
                self.publisher,
                self.purpose,
                self.strand,
                self.key,
            ]
            .iter()
            .any(|s| s.trim().is_empty() || s.len() > 1024)
        {
            return Err(deny());
        }
        let root = Root::directory(self.directory, Default::default())?;
        let (volume, id) = root.directory_identity()?;
        let birth = root
            .directory_created()?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| deny())?
            .as_nanos();
        if birth == 0 {
            return Err(deny());
        }
        let object = format!(
            "{volume:x}:{birth:x}:{}",
            base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, id)
        );
        let path = sha256::hex(self.directory.as_os_str().as_encoded_bytes());
        let binding = json!({
            "scope":{"app":self.app,"publisher":self.publisher,"principal":self.principal,
                "provider":"local-directory-v1","operation":"read-directory","object_key":object,
                "limits":json!([self.strand,self.key,"read-only"]).to_string()},
            "capability":"std.os.Directory@1","purpose":self.purpose,"directory_key":path,
            "policy_version":self.policy_version,"generation":self.generation
        });
        Ok((root, binding))
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Decision {
    binding: Value,
    issued: i64,
    expires: i64,
    withdrawn: Option<i64>,
}
#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct History {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    principal: String,
    clock: i64,
    items: Vec<Decision>,
}

/// Compare and display the exact offer, including the separately held display
/// path. The serial is reserved only when approve succeeds.
pub struct Offer {
    serial: i64,
    binding: Value,
    path: PathBuf,
    expires: i64,
}
fn evidence(binding: &Value, serial: i64) -> Value {
    json!({"binding":binding,"serial":serial,"verified":true,"sensitive":false,"delegated":false,"preview":false})
}
impl Offer {
    pub fn value(&self) -> Value {
        json!({"evidence":evidence(&self.binding,self.serial),"expires":self.expires})
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// The history is authoritative even when an older copy of the X UI state is
/// restored. The host must independently protect this file against rollback.
pub struct DirectoryBook {
    file: File,
    state: History,
    failed: bool,
}
const MAX: u64 = 2 << 20;
impl DirectoryBook {
    pub fn create(path: &Path, principal: &str) -> io::Result<Self> {
        Self::create_for(path, principal, None)
    }
    fn create_for(path: &Path, principal: &str, provider: Option<String>) -> io::Result<Self> {
        if principal.trim().is_empty() || principal.len() > 1024 {
            return Err(deny());
        }
        let file = Self::open(path, true)?;
        let mut book = Self {
            file,
            state: History {
                provider,
                principal: principal.into(),
                ..History::default()
            },
            failed: false,
        };
        book.store()?;
        Ok(book)
    }
    pub fn recover(path: &Path, principal: &str) -> io::Result<Self> {
        Self::recover_for(path, principal, None)
    }
    fn recover_for(path: &Path, principal: &str, provider: Option<String>) -> io::Result<Self> {
        let mut file = Self::open(path, false)?;
        let mut data = Vec::new();
        Read::by_ref(&mut file)
            .take(MAX + 1)
            .read_to_end(&mut data)?;
        if data.len() as u64 > MAX
            || data.len() < 64
            || data[..64] != *sha256::hex(&data[64..]).as_bytes()
        {
            return Err(invalid());
        }
        let state: History = serde_json::from_slice(&data[64..])?;
        if state.provider != provider || state.principal != principal || state.items.len() > 128 {
            return Err(deny());
        }
        Ok(Self {
            file,
            state,
            failed: false,
        })
    }
    fn open(path: &Path, create: bool) -> io::Result<File> {
        if !path.is_absolute() {
            return Err(deny());
        }
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create_new(create);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            opts.share_mode(0).custom_flags(0x00200000);
        }
        let file = opts.open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(deny());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.mode() & 0o077 != 0 || meta.nlink() != 1 {
                return Err(deny());
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(deny());
            }
        }
        file.try_lock().map_err(io::Error::from)?;
        Ok(file)
    }
    // Fail closed on an interrupted write: a truncated or mixed record cannot
    // be read as a shorter valid history. Never recreate a damaged book.
    fn store(&mut self) -> io::Result<()> {
        if self.failed {
            return Err(deny());
        }
        self.failed = true;
        let data = serde_json::to_vec(&self.state)?;
        if data.len() + 64 > MAX as usize {
            return Err(invalid());
        }
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(sha256::hex(&data).as_bytes())?;
        self.file.write_all(&data)?;
        self.file.set_len(data.len() as u64 + 64)?;
        self.file.sync_all()?;
        self.failed = false;
        Ok(())
    }

    fn clock(&self, r: &Request<'_>) -> io::Result<i64> {
        let t = now()?;
        if self.failed || t < self.state.clock || self.state.principal != r.principal {
            return Err(deny());
        }
        Ok(t)
    }
    pub fn offer(&self, r: &Request<'_>, expires: i64) -> io::Result<Offer> {
        if self.clock(r)? >= expires || self.state.items.len() >= 128 {
            return Err(deny());
        }
        let (_, binding) = r.resolve()?;
        self.make_offer(binding, r.directory, expires)
    }
    fn make_offer(&self, binding: Value, path: &Path, expires: i64) -> io::Result<Offer> {
        let offer = Offer {
            serial: self.state.items.len() as i64 + 1,
            binding,
            path: path.to_owned(),
            expires,
        };
        if serde_json::to_vec(&offer.value())?.len() > 8192 {
            return Err(invalid());
        }
        Ok(offer)
    }
    /// Call only after the authenticated UI confirmed this exact offer.
    pub fn approve(&mut self, offer: Offer, current: &Request<'_>) -> io::Result<i64> {
        let fresh = self.offer(current, offer.expires)?;
        if fresh.value() != offer.value() || fresh.path != offer.path {
            return Err(deny());
        }
        let issued = self.clock(current)?;
        self.record(offer, issued)
    }
    fn record(&mut self, offer: Offer, issued: i64) -> io::Result<i64> {
        if issued >= offer.expires {
            return Err(deny());
        }
        self.state.clock = issued;
        self.state.items.push(Decision {
            binding: offer.binding,
            issued,
            expires: offer.expires,
            withdrawn: None,
        });
        self.store()?;
        Ok(offer.serial)
    }
    fn index(&self, serial: i64) -> io::Result<usize> {
        if serial <= 0 || serial as usize > self.state.items.len() {
            return Err(deny());
        }
        Ok(serial as usize - 1)
    }
    fn check(&self, serial: i64, current: &Request<'_>) -> io::Result<(Root, Value, i64)> {
        let d = &self.state.items[self.index(serial)?];
        if d.withdrawn.is_some() || self.clock(current)? >= d.expires {
            return Err(deny());
        }
        let (root, binding) = current.resolve()?;
        let t = self.clock(current)?;
        if d.binding != binding || t < d.issued || t >= d.expires {
            return Err(deny());
        }
        Ok((root, evidence(&binding, serial), t))
    }
    /// Pass to the trusted X history for its independent may_request decision.
    pub fn proof(&self, serial: i64, current: &Request<'_>) -> io::Result<Value> {
        Ok(self.check(serial, current)?.1)
    }
    /// Run one bounded operation after may_request. The host reserves this
    /// Runtime key exclusively for the book, without concurrent replacement.
    /// Only the exact checked handle is installed. No grant survives the call.
    pub fn with_directory<T>(
        &mut self,
        serial: i64,
        current: &Request<'_>,
        rt: &Runtime,
        wait: Duration,
        op: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let (root, _, t) = self.check(serial, current).map_err(|e| e.to_string())?;
        self.state.clock = t;
        self.store().map_err(|e| e.to_string())?;
        if self.clock(current).map_err(|e| e.to_string())?
            >= self.state.items[serial as usize - 1].expires
        {
            return Err("the directory approval has expired".into());
        }
        rt.allow_listing_once(current.strand, current.key, root, wait)?;
        let mut closed = None;
        let lease = Lease {
            rt,
            strand: current.strand,
            key: current.key,
            closed: &mut closed,
        };
        let answer = op();
        drop(lease);
        if !closed.is_some_and(|drain| drain.wait(wait)) {
            self.failed = true;
            return Err("the directory is still in use and cannot be kept".into());
        }
        answer
    }
    /// Revocation is serialized with the scoped operations. It is allowed after
    /// expiry or clock rollback and does not erase the original decision.
    pub fn withdraw(&mut self, serial: i64) -> io::Result<()> {
        if self.failed {
            return Err(deny());
        }
        let n = self.index(serial)?;
        if self.state.items[n].withdrawn.is_none() {
            self.state.clock = self.state.clock.max(now().unwrap_or_default());
            self.state.items[n].withdrawn = Some(self.state.clock);
            self.store()?;
        }
        Ok(())
    }
}
struct Lease<'a> {
    rt: &'a Runtime,
    strand: &'a str,
    key: &'a str,
    closed: &'a mut Option<crate::LocalDrain>,
}
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        *self.closed = Some(self.rt.revoke_local(self.strand, self.key, Duration::ZERO));
    }
}
