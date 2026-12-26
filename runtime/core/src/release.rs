//! Signed, uncompressed application and toolchain packages. See RELEASE.md.
pub mod launcher;
mod native;
mod signature;
pub use native::{inspect, Image};
pub use signature::digest;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub type Digest = [u8; 32];
const MAGIC: &[u8] = b"XLOOM-RELEASE\x01";
const HEADER: usize = 1024 * 1024;
const MAX: usize = 512 << 20;

/// A trusted build inventory entry. The version and licensing decision come
/// from the signed tool inventory, never from the candidate application.
pub struct Tool {
    pub name: String,
    pub version: String,
    pub host: Platform,
    pub target: Platform,
    pub location: PathBuf,
    pub digest: Digest,
    pub licensed: bool,
}
/// Select a unique executable and verify its bytes before use. As for staging,
/// callers must keep the tool directory under exclusive trusted control.
pub fn locate<'a>(
    inventory: &'a [Tool],
    name: &str,
    version: &str,
    target: Platform,
) -> Result<&'a Path> {
    ensure!(
        !name.trim().is_empty() && !version.trim().is_empty(),
        "empty tool identity"
    );
    let mut entries = inventory.iter().filter(|t| {
        t.host == Platform::host() && t.target == target && t.name == name && t.version == version
    });
    let tool = entries.next().context("tool not found")?;
    ensure!(
        entries.next().is_none() && tool.licensed,
        "ambiguous or unlicensed tool"
    );
    let path = tool.location.as_path();
    clean_parent(path.parent().context("missing tool directory")?)?;
    regular(path, false)?;
    let mut data = Vec::new();
    File::open(path)?
        .take(MAX as u64 + 1)
        .read_to_end(&mut data)?;
    ensure!(
        data.len() <= MAX && digest(&data)? == tool.digest,
        "changed tool"
    );
    let binary = inspect(&data)?;
    ensure!(
        binary.target == tool.host && !binary.library,
        "unexpected tool image"
    );
    Ok(path)
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    WindowsX64,
    LinuxX64,
}
impl Platform {
    pub fn host() -> Self {
        if cfg!(windows) {
            Self::WindowsX64
        } else {
            Self::LinuxX64
        }
    }
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Bundle {
    Application,
    Toolchain,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Executable,
    CompilerTool,
    Library,
    Asset,
}
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub packed: usize,
    pub expanded: usize,
    pub digest: Digest,
}
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Dependency {
    Provided { name: String, version: String },
    Bundled { name: String, digest: Digest },
}
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub product: String,
    pub version: String,
    pub target: Platform,
    pub bundle: Bundle,
    pub entry: String,
    pub files: Vec<Entry>,
    pub dependencies: Vec<Dependency>,
}
#[derive(Clone, Copy)]
pub struct Limits {
    pub count: usize,
    pub packed: usize,
    pub expanded: usize,
    pub single: usize,
}
/// Trusted inventory, independent of the archive and of the publisher's claims.
/// executable roles must be approved in the build ledger. The target probe must
/// resolve each provided dependency against the actual installation.
#[derive(Clone)]
pub struct Policy {
    pub publisher: [u8; 64],
    pub product: String,
    pub target: Platform,
    pub bundle: Bundle,
    pub limits: Limits,
    pub roles: BTreeMap<Digest, Kind>,
    pub provided: BTreeMap<String, String>,
}
fn part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-.".contains(&b))
        && !matches!(
            s.split('.').next().unwrap(),
            "con"
                | "prn"
                | "aux"
                | "nul"
                | "com1"
                | "com2"
                | "com3"
                | "com4"
                | "com5"
                | "com6"
                | "com7"
                | "com8"
                | "com9"
                | "lpt1"
                | "lpt2"
                | "lpt3"
                | "lpt4"
                | "lpt5"
                | "lpt6"
                | "lpt7"
                | "lpt8"
                | "lpt9"
        )
}
fn name(s: &str) -> bool {
    s.len() <= 240 && s.split('/').all(part)
}
fn parent(s: &str) -> &str {
    s.rsplit_once('/').map_or("", |(p, _)| p)
}
fn leaf(s: &str) -> &str {
    s.rsplit('/').next().unwrap()
}

impl Manifest {
    fn validate(&self, p: &Policy) -> Result<usize> {
        ensure!(
            self.format == 1
                && part(&self.product)
                && part(&self.version)
                && self.product == p.product
                && self.target == p.target
                && self.bundle == p.bundle,
            "release identity mismatch"
        );
        let b = p.limits;
        ensure!(
            b.count > 0
                && b.single > 0
                && b.packed > 0
                && b.expanded > 0
                && self.files.len() <= b.count.min(4096)
                && self.dependencies.len() <= b.count.min(4096),
            "release limits"
        );
        let mut total = 0usize;
        let mut files = BTreeSet::new();
        let mut dirs = BTreeSet::new();
        let mut libs = BTreeMap::new();
        let mut found = false;
        for f in &self.files {
            let path = f.name.as_str();
            ensure!(
                name(path) && !dirs.contains(path) && files.insert(path),
                "invalid or duplicate archive path"
            );
            for (at, _) in path.match_indices('/') {
                let d = &path[..at];
                ensure!(!files.contains(d), "path prefix conflict");
                dirs.insert(d);
            }
            ensure!(
                f.packed == f.expanded
                    && f.expanded <= b.single
                    && f.expanded <= b.expanded.min(b.packed).min(MAX) - total,
                "size limit"
            );
            total += f.expanded;
            if f.kind == Kind::Asset {
                continue;
            }
            ensure!(f.expanded > 0, "empty image");
            if f.kind == Kind::Library {
                ensure!(parent(path) == parent(&self.entry), "non-local library");
                libs.insert(path, f.digest);
            } else {
                ensure!(
                    (f.kind == Kind::CompilerTool) == (self.bundle == Bundle::Toolchain)
                        && p.roles.get(&f.digest) == Some(&f.kind),
                    "unapproved executable role"
                );
                found |= path == self.entry;
            }
        }
        ensure!(found, "missing release entry");
        let mut locked = BTreeSet::new();
        for d in &self.dependencies {
            match d {
                Dependency::Provided {
                    name: n,
                    version: v,
                } => {
                    ensure!(
                        part(n)
                            && part(v)
                            && locked.insert(n.as_str())
                            && !files.iter().any(|f| leaf(f) == n)
                            && p.provided.get(n) == Some(v),
                        "missing or shadowed system dependency"
                    );
                }
                Dependency::Bundled { name: n, digest: h } => {
                    ensure!(
                        locked.insert(leaf(n)) && libs.remove(n.as_str()) == Some(*h),
                        "unlocked library"
                    );
                }
            }
        }
        ensure!(libs.is_empty(), "missing bundled dependency");
        Ok(total)
    }
}
fn check_file(p: &Policy, m: &Manifest, f: &Entry, bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() == f.expanded && digest(bytes)? == f.digest,
        "content mismatch: {}",
        f.name
    );
    if f.kind == Kind::Asset {
        ensure!(
            !bytes.starts_with(b"MZ")
                && !bytes.starts_with(b"\x7fELF")
                && !bytes.starts_with(b"#!")
                && !matches!(
                    leaf(&f.name).rsplit('.').next(),
                    Some(
                        "exe"
                            | "dll"
                            | "cmd"
                            | "bat"
                            | "ps1"
                            | "so"
                            | "com"
                            | "scr"
                            | "vbs"
                            | "msi"
                            | "sh"
                    )
                ),
            "executable asset"
        );
        return Ok(());
    }
    // X strand images use the same no-entry PE subset on both targets.
    if f.name.ends_with(".xs") {
        ensure!(f.kind == Kind::Library, "strand must be a locked library");
        return x_link::validate_image(bytes);
    }
    let image = inspect(bytes)?;
    ensure!(
        image.target == p.target && image.library == (f.kind == Kind::Library),
        "platform or file role mismatch"
    );
    for import in &image.imports {
        ensure!(
            m.dependencies.iter().any(|d| match d {
                Dependency::Provided { name, .. } => name == import,
                Dependency::Bundled { name, .. } =>
                    image.local_search && parent(name) == parent(&f.name) && leaf(name) == import,
            }),
            "unlocked native import: {import}"
        );
    }
    Ok(())
}

/// The signer receives a domain-separated manifest containing all payload hashes.
/// Its private key never enters the archive or verification policy.
pub fn pack(
    manifest: &Manifest,
    files: &BTreeMap<String, Vec<u8>>,
    policy: &Policy,
    sign: impl FnOnce(&[u8]) -> Result<[u8; 64]>,
) -> Result<Vec<u8>> {
    manifest.validate(policy)?;
    ensure!(files.len() == manifest.files.len(), "unexpected file set");
    let header = serde_json::to_vec(manifest)?;
    ensure!(header.len() <= HEADER, "manifest too large");
    let mut bytes = MAGIC.to_vec();
    bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&header);
    for f in &manifest.files {
        check_file(
            policy,
            manifest,
            f,
            files.get(&f.name).context("missing file")?,
        )?;
    }
    let signature = sign(&bytes)?;
    signature::verify(&policy.publisher, &signature, &bytes)?;
    bytes.extend_from_slice(&signature);
    for f in &manifest.files {
        bytes.extend_from_slice(&files[&f.name]);
    }
    Ok(bytes)
}
pub struct Verified<'a> {
    manifest: Manifest,
    payload: &'a [u8],
    stamp: Digest,
}
pub fn verify<'a>(archive: &'a [u8], policy: &Policy) -> Result<Verified<'a>> {
    let rest = archive.strip_prefix(MAGIC).context("bad release magic")?;
    ensure!(
        rest.len() >= 68 && rest.len() <= MAX + HEADER + 68,
        "invalid release size"
    );
    let size = u32::from_le_bytes(rest[..4].try_into()?) as usize;
    ensure!(
        size <= HEADER && size + 68 <= rest.len(),
        "invalid manifest size"
    );
    let sig = &rest[4 + size..68 + size];
    signature::verify(
        &policy.publisher,
        sig.try_into()?,
        &archive[..MAGIC.len() + 4 + size],
    )?;
    let manifest: Manifest = serde_json::from_slice(&rest[4..4 + size])?;
    let payload = &rest[68 + size..];
    ensure!(
        manifest.validate(policy)? == payload.len(),
        "unexpected payload size"
    );
    let mut remaining = payload;
    for f in &manifest.files {
        let (data, tail) = remaining.split_at(f.expanded);
        check_file(policy, &manifest, f, data)?;
        remaining = tail;
    }
    Ok(Verified {
        manifest,
        payload,
        stamp: digest(archive)?,
    })
}
fn regular(path: &Path, dir: bool) -> Result<()> {
    let m = path.symlink_metadata()?;
    ensure!(
        if dir { m.is_dir() } else { m.is_file() },
        "not a plain file or directory"
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(m.file_attributes() & 0x400 == 0, "reparse point");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(dir || m.nlink() == 1, "hard link");
    }
    Ok(())
}
fn clean_parent(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute()
            && !path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir)),
        "managed path must be absolute"
    );
    for p in path.ancestors() {
        regular(p, true)?;
    }
    Ok(())
}
fn new_dir(path: &Path) -> Result<()> {
    let b = fs::DirBuilder::new();
    #[cfg(unix)]
    let mut b = b;
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(path)?;
    regular(path, true)
}
impl Verified<'_> {
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }
    pub fn archive_digest(&self) -> Digest {
        self.stamp
    }
    /// Caller holds an exclusive lock on a private installation root. A failed
    /// candidate remains unpublished and must never be treated as an installation.
    pub fn stage(&self, dir: &Path) -> Result<PathBuf> {
        ensure!(self.manifest.target == Platform::host(), "foreign target");
        clean_parent(dir.parent().context("invalid stage path")?)?;
        new_dir(dir)?;
        let mut remaining = self.payload;
        let mut made = BTreeSet::new();
        for entry in &self.manifest.files {
            let mut path = dir.to_path_buf();
            let mut parts = entry.name.split('/').peekable();
            while let Some(part) = parts.next() {
                path.push(part);
                if parts.peek().is_some() {
                    if made.insert(path.clone()) {
                        new_dir(&path)?;
                    } else {
                        regular(&path, true)?;
                    }
                }
            }
            let mut file = File::create_new(&path)?;
            let (data, tail) = remaining.split_at(entry.expanded);
            remaining = tail;
            for chunk in data.chunks(65536) {
                file.write_all(chunk)?;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(
                    if matches!(entry.kind, Kind::Executable | Kind::CompilerTool) {
                        0o700
                    } else {
                        0o600
                    },
                ))?;
            }
            file.sync_all()?;
        }
        self.preflight(dir)
    }
    /// Verify exact installed contents against the signed archive before launch.
    pub fn preflight(&self, dir: &Path) -> Result<PathBuf> {
        ensure!(self.manifest.target == Platform::host(), "foreign target");
        clean_parent(dir)?;
        let mut expected = BTreeSet::new();
        for entry in &self.manifest.files {
            let path = dir.join(&entry.name);
            for component in path.ancestors().skip(1).take_while(|p| *p != dir) {
                expected.insert(component.to_path_buf());
            }
            expected.insert(path);
        }
        let mut pending = vec![dir.to_owned()];
        while let Some(parent) = pending.pop() {
            regular(&parent, true)?;
            for item in fs::read_dir(parent)? {
                let item = item?;
                let path = item.path();
                ensure!(expected.remove(&path), "unlisted path");
                if item.file_type()?.is_dir() {
                    pending.push(path);
                } else {
                    regular(&path, false)?;
                }
            }
        }
        ensure!(expected.is_empty(), "incomplete installation");
        for entry in &self.manifest.files {
            let path = dir.join(&entry.name);
            regular(&path, false)?;
            let mut file = File::open(&path)?;
            #[cfg(windows)]
            {
                use std::os::windows::io::AsRawHandle;
                use windows_sys::Win32::Storage::FileSystem::{
                    GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
                };
                let mut info = BY_HANDLE_FILE_INFORMATION::default();
                ensure!(
                    unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0
                        && info.nNumberOfLinks == 1,
                    "linked or inaccessible file"
                );
            }
            let mut data = Vec::new();
            (&mut file)
                .take(entry.expanded as u64 + 1)
                .read_to_end(&mut data)?;
            ensure!(
                data.len() == entry.expanded && digest(&data)? == entry.digest,
                "invalid installed file"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = file.metadata()?.permissions().mode();
                ensure!(
                    mode & 0o7777
                        == if matches!(entry.kind, Kind::Executable | Kind::CompilerTool) {
                            0o700
                        } else {
                            0o600
                        },
                    "modified file permissions"
                );
            }
        }
        Ok(dir.join(&self.manifest.entry))
    }
}
