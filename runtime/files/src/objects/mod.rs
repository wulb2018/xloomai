//! Per-component file operations for explicitly granted OS objects.
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(unix, path = "linux.rs")]
mod os;
pub mod watch;

pub type Names = Vec<OsString>;
/// Identity of a host-held file without reopening its name.
pub fn file_identity(file: &File) -> io::Result<(u64, Vec<u8>)> {
    os::identity(file)
}
type Result<T> = io::Result<T>;
#[derive(Default, Clone, Copy)]
pub struct Rights {
    pub write: bool,
    pub links: bool,
    pub permissions: bool,
    pub recycle: bool,
    pub delete: bool,
}
#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Access {
    Read,
    Update,
    Append,
}
#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Creation {
    Existing,
    Exclusive,
    OpenOrCreate,
    Truncate,
}
pub enum Target {
    Single,
    Child(Names),
    Temporary(Names),
}
pub struct Options {
    pub target: Target,
    pub access: Access,
    pub creation: Creation,
    pub sparse: bool,
}

pub struct Root {
    origin: Option<std::path::PathBuf>,
    file: File,
    single: Option<Access>,
    rights: Rights,
    serial: Arc<Mutex<()>>,
    own: Mutex<Arc<Own>>,
}
/// The host's own files inside a granted directory. Nobody else may touch them.
/// Names catch the ones that do not exist yet, identities catch other spellings.
#[derive(Default)]
struct Own {
    names: Vec<Names>,
    nodes: Vec<Identity>,
    /// Directories that contain one of them. They must not be moved away.
    above: Vec<Identity>,
}
type Identity = (u64, Vec<u8>);
/// Keep these handles until process creation has consumed the directory.
pub struct WorkingDirectory {
    path: std::path::PathBuf,
    _held: Vec<File>,
}
impl WorkingDirectory {
    pub fn path(&self) -> &Path {
        &self.path
    }
}
impl Root {
    pub fn directory_identity(&self) -> Result<(u64, Vec<u8>)> {
        if self.single.is_some() {
            return Err(deny());
        }
        os::identity(&self.file)
    }
    /// Additional evidence for reopening a remembered directory. Read from
    /// the held object, not the path. Never substitute modification time.
    pub fn directory_created(&self) -> Result<std::time::SystemTime> {
        if self.single.is_some() {
            return Err(deny());
        }
        self.file.metadata()?.created()
    }
    /// Compare a separate program grant with the original watch handle and
    /// current path. Neither the name alone nor the watch confers spawn rights.
    pub fn working_directory(&self, expected: &Path) -> Result<WorkingDirectory> {
        if self.origin.as_deref() != Some(expected) {
            return Err(deny());
        }
        let original = self.directory_identity()?;
        #[cfg(windows)]
        let (file, path, mut held) = {
            use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
            let mut held = Vec::new();
            let mut prefix = std::path::PathBuf::new();
            for part in expected.components() {
                prefix.push(part);
                if matches!(part, std::path::Component::ParentDir) {
                    return Err(deny());
                }
                if !matches!(part, std::path::Component::Normal(_)) {
                    continue;
                }
                // No FILE_SHARE_DELETE until CreateProcess has used the path.
                let dir = File::options()
                    .access_mode(0x80)
                    .share_mode(3)
                    .custom_flags(0x02000000 | 0x00200000)
                    .open(&prefix)?;
                if !dir.metadata()?.is_dir() || dir.metadata()?.file_attributes() & 0x400 != 0 {
                    return Err(deny());
                }
                held.push(dir);
            }
            (os::root(expected, None)?, expected.to_owned(), held)
        };
        #[cfg(unix)]
        let (file, path, mut held) = {
            use std::os::fd::AsRawFd;
            let file = os::root(expected, None)?;
            let path = std::path::PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
            (file, path, vec![])
        };
        if os::identity(&file)? != original {
            return Err(deny());
        }
        held.push(file);
        Ok(WorkingDirectory { path, _held: held })
    }
}
pub struct Opened {
    file: File,
    access: Access,
    serial: Arc<Mutex<()>>,
    temporary: Option<(File, OsString)>,
    sealed: bool,
    locked: bool,
    pub position: u64,
}
#[derive(Default)]
pub struct Evidence {
    pub visible: Option<bool>,
    pub backup: Option<bool>,
    pub file_synced: bool,
    pub directory_synced: bool,
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidInput.into()
}
fn deny() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}
fn unsupported() -> io::Error {
    io::ErrorKind::Unsupported.into()
}
fn regular(m: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    m.is_file()
}
fn same_name(a: &OsStr, b: &OsStr) -> bool {
    match (a.to_str(), b.to_str()) {
        (Some(a), Some(b)) => crate::system::same(a, b),
        _ => a == b,
    }
}
fn check(name: &OsStr) -> Result<()> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.as_encoded_bytes().iter().any(|&b| b == 0 || b == b'/')
    {
        return Err(invalid());
    }
    if name.as_encoded_bytes().first() == Some(&b'.') {
        return Err(deny());
    }
    #[cfg(windows)]
    {
        let s = name.to_string_lossy();
        if !crate::spelled(&s) || crate::hidden(&s) || s.contains(['<', '>', '"', '|', '?', '*']) {
            return Err(invalid());
        }
    }
    Ok(())
}

impl Root {
    /// The embedding application supplies a trusted root and its parent path.
    pub fn directory(path: &Path, rights: Rights) -> Result<Self> {
        let file = os::root(path, None)?;
        if !file.metadata()?.is_dir() {
            return Err(invalid());
        }
        Ok(Self {
            file,
            single: None,
            origin: Some(path.to_owned()),
            rights,
            serial: Arc::default(),
            own: Mutex::default(),
        })
    }
    /// Keep the host's own files out of reach. `own` holds resolved paths, as for
    /// [`crate::Folder::perform`]. Call it again before an operation if they may have changed.
    pub fn protect(&self, own: &[std::path::PathBuf]) {
        let mut found = Own::default();
        let Some(origin) = self.origin.as_deref().filter(|_| !own.is_empty()) else {
            return;
        };
        let origin = origin.canonicalize().unwrap_or_else(|_| origin.into());
        let identity = |p: &Path| {
            let dir = os::root(p.parent()?, None).ok()?;
            os::identity(&os::node(&dir, p.file_name()?).ok()?).ok()
        };
        for path in own {
            let Ok(rest) = path.strip_prefix(&origin) else {
                // The whole grant lies inside a directory of the host.
                if origin.starts_with(path) {
                    found.names.push(vec![]);
                }
                continue;
            };
            found.names.push(rest.iter().map(OsStr::to_owned).collect());
            found.nodes.extend(identity(path));
            let above = path.ancestors().skip(1);
            let above = above.take_while(|p| *p != origin);
            found.above.extend(above.filter_map(identity));
        }
        *self.own.lock().unwrap() = Arc::new(found);
    }
    /// `whole`: the operation moves or removes everything below `path` too.
    fn guard(&self, path: &[OsString], node: Option<&File>, whole: bool) -> Result<()> {
        let own = self.own.lock().unwrap().clone();
        if own.names.is_empty() {
            return Ok(());
        }
        let within = |a: &[OsString], b: &[OsString]| {
            a.len() >= b.len() && a.iter().zip(b).all(|(a, b)| same_name(a, b))
        };
        let named = |p: &Names| within(path, p) || whole && within(p, path);
        let id = node.and_then(|f| os::identity(f).ok());
        let id = id.as_ref();
        if own.names.iter().any(named)
            || id.is_some_and(|i| own.nodes.contains(i) || whole && own.above.contains(i))
        {
            return Err(deny());
        }
        Ok(())
    }
    pub fn single(path: &Path, access: Access) -> Result<Self> {
        let file = os::root(path, Some(access))?;
        if !file.metadata()?.is_file() {
            return Err(invalid());
        }
        Ok(Self {
            file,
            single: Some(access),
            origin: None,
            rights: Rights::default(),
            serial: Arc::default(),
            own: Mutex::default(),
        })
    }

    /// Pin an existing descendant without resolving any component by ambient path.
    pub fn subdirectory(&self, path: &[OsString]) -> Result<Self> {
        Ok(Self {
            file: self.walk(path)?,
            origin: None,
            single: None,
            rights: self.rights,
            serial: self.serial.clone(),
            own: Mutex::default(),
        })
    }
    fn walk(&self, path: &[OsString]) -> Result<File> {
        if self.single.is_some() {
            return Err(deny());
        }
        if path.len() > 256 {
            return Err(invalid());
        }
        let mut dir = self.file.try_clone()?;
        self.guard(&[], None, false)?;
        for (i, name) in path.iter().enumerate() {
            check(name)?;
            dir = os::enter(&dir, name)?;
            self.guard(&path[..=i], Some(&dir), false)?;
        }
        Ok(dir)
    }
    fn parent<'a>(&self, path: &'a [OsString]) -> Result<(File, &'a OsStr)> {
        self.place(path, false)
    }
    /// Like `parent`, for an operation that takes the whole tree along.
    fn place<'a>(&self, path: &'a [OsString], whole: bool) -> Result<(File, &'a OsStr)> {
        let (last, rest) = path.split_last().ok_or_else(invalid)?;
        check(last)?;
        let dir = self.walk(rest)?;
        if !self.own.lock().unwrap().names.is_empty() {
            let node = os::node(&dir, last).ok();
            self.guard(path, node.as_ref(), whole)?;
        }
        Ok((dir, last))
    }
    pub fn open(&self, options: Options) -> Result<Opened> {
        let Options {
            target,
            access,
            creation,
            sparse,
        } = options;
        if (access == Access::Read && creation != Creation::Existing)
            || (creation == Creation::Truncate && access != Access::Update)
            || (sparse && creation != Creation::Exclusive)
        {
            return Err(invalid());
        }
        if self.single.is_none() && access != Access::Read && !self.rights.write {
            return Err(deny());
        }
        let mut temporary = None;
        let file = match target {
            Target::Single if self.single == Some(access) && creation == Creation::Existing => {
                os::duplicate(&self.file, access)?
            }
            Target::Single => return Err(deny()),
            Target::Child(path) => {
                let (dir, name) = self.parent(&path)?;
                os::open(&dir, name, access, creation, sparse, false)?
            }
            Target::Temporary(path) => {
                if access != Access::Update || creation != Creation::Exclusive {
                    return Err(invalid());
                }
                let dir = self.walk(&path)?;
                static NEXT: AtomicU64 = AtomicU64::new(0);
                let name = OsString::from(format!(
                    ".x-stage-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                let file = os::open(&dir, &name, access, creation, sparse, true)?;
                temporary = Some((dir, name));
                file
            }
        };
        Ok(Opened {
            file,
            access,
            serial: self.serial.clone(),
            temporary,
            sealed: false,
            locked: false,
            position: 0,
        })
    }
}
impl Opened {
    /// Query the held object, without a second path lookup.
    pub fn link_count(&self) -> Result<u64> {
        self.active()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Ok(self.metadata()?.nlink())
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::{
                GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
            };
            let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
            // SAFETY: handle remains open and Windows fills the buffer on success.
            if unsafe { GetFileInformationByHandle(self.file.as_raw_handle(), info.as_mut_ptr()) }
                == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(unsafe { info.assume_init() }.nNumberOfLinks.into())
        }
    }
    fn active(&self) -> Result<()> {
        if self.sealed {
            return Err(invalid());
        }
        Ok(())
    }
    pub fn metadata(&self) -> Result<std::fs::Metadata> {
        self.active()?;
        self.file.metadata()
    }
    pub fn identity(&self) -> Result<(u64, Vec<u8>)> {
        self.active()?;
        os::identity(&self.file)
    }
    pub fn read_at(&mut self, start: u64, len: usize) -> Result<Vec<u8>> {
        self.active()?;
        if self.access == Access::Append {
            return Err(deny());
        }
        range(start, len)?;
        let mut bytes = vec![0; len];
        let _guard = self.serial.lock().unwrap();
        self.file.seek(SeekFrom::Start(start))?;
        let n = self.file.read(&mut bytes)?;
        bytes.truncate(n);
        Ok(bytes)
    }
    pub fn seek(&self, base: u32, offset: i64) -> Result<u64> {
        self.active()?;
        if self.access == Access::Append {
            return Err(deny());
        }
        let origin = match base {
            0 => 0,
            1 => self.position,
            2 => self.metadata()?.len(),
            _ => return Err(invalid()),
        };
        origin
            .checked_add_signed(offset)
            .filter(|&n| n <= i64::MAX as u64)
            .ok_or_else(invalid)
    }
    pub fn write(&mut self, start: Option<u64>, data: &[u8]) -> Result<usize> {
        self.active()?;
        if self.access == Access::Read {
            return Err(deny());
        }
        let _guard = self.serial.lock().unwrap();
        if self.access == Access::Append {
            if start.is_some() {
                return Err(deny());
            }
            range(self.file.metadata()?.len(), data.len())?;
        } else {
            let position = start.unwrap_or(self.position);
            range(position, data.len())?;
            self.file.seek(SeekFrom::Start(position))?;
        }
        let n = self.file.write(data)?;
        if n == 0 && !data.is_empty() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        if start.is_none() && self.access == Access::Update {
            self.position += n as u64
        }
        Ok(n)
    }
    pub fn resize(&self, n: u64) -> Result<()> {
        self.active()?;
        if self.access != Access::Update {
            return Err(deny());
        }
        range(n, 0)?;
        self.file.set_len(n)
    }
    pub fn sync(&self, full: bool) -> Result<()> {
        self.active()?;
        if full {
            self.file.sync_all()
        } else {
            self.file.sync_data()
        }
    }
    pub fn lock(&mut self, exclusive: bool) -> Result<()> {
        self.active()?;
        if self.locked {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        let result = if exclusive {
            self.file.try_lock()
        } else {
            self.file.try_lock_shared()
        };
        result.map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => io::Error::from(io::ErrorKind::ResourceBusy),
            std::fs::TryLockError::Error(e) => e,
        })?;
        self.locked = true;
        Ok(())
    }
    pub fn unlock(&mut self) -> Result<()> {
        self.active()?;
        if self.locked {
            self.file.unlock()?;
            self.locked = false
        }
        Ok(())
    }
}
fn range(start: u64, n: usize) -> Result<()> {
    if n > 4 << 20 || start.saturating_add(n as u64) > i64::MAX as u64 {
        return Err(invalid());
    }
    Ok(())
}
pub struct Info {
    pub metadata: std::fs::Metadata,
    pub identity: Option<(u64, Vec<u8>)>,
}
fn info(file: &File) -> Result<Info> {
    Ok(Info {
        metadata: file.metadata()?,
        identity: os::identity(file).ok(),
    })
}
impl Root {
    pub fn info(&self, path: &[OsString]) -> Result<Info> {
        if path.is_empty() {
            return info(&self.walk(path)?);
        }
        let (dir, n) = self.parent(path)?;
        info(&os::node(&dir, n)?)
    }
    pub fn entries(&self, path: &[OsString]) -> Result<Vec<(OsString, Info)>> {
        let dir = self.walk(path)?;
        let _guard = self.serial.lock().unwrap();
        Ok(self.visible(path, Self::list_dir(&dir)?))
    }
    /// Leave out the host's own files.
    fn visible(
        &self,
        path: &[OsString],
        mut found: Vec<(OsString, Info)>,
    ) -> Vec<(OsString, Info)> {
        if !self.own.lock().unwrap().names.is_empty() {
            let mut at = path.to_vec();
            found.retain(|(name, _)| {
                at.push(name.clone());
                let shown = self.guard(&at, None, false).is_ok();
                at.pop();
                shown
            });
        }
        found
    }
    fn list_dir(dir: &File) -> Result<Vec<(OsString, Info)>> {
        let mut names = os::entries(dir)?;
        names.sort();
        names
            .into_iter()
            .map(|name| {
                let meta = info(&os::node(dir, &name)?)?;
                Ok((name, meta))
            })
            .collect()
    }
    pub fn link_target(&self, path: &[OsString]) -> Result<OsString> {
        let (p, n) = self.parent(path)?;
        os::read_link(&p, n)
    }
    fn writable(&self) -> Result<()> {
        if !self.rights.write {
            return Err(deny());
        }
        Ok(())
    }
    pub fn make(&self, path: &[OsString]) -> Result<()> {
        self.writable()?;
        let (p, n) = self.parent(path)?;
        os::make(&p, n)
    }
    pub fn copy_file(&self, src: &[OsString], dest: &[OsString]) -> Result<()> {
        self.writable()?;
        let (p, n) = self.parent(src)?;
        let (to, d) = self.parent(dest)?;
        let mut from = os::open(&p, n, Access::Read, Creation::Existing, false, false)?;
        let mut new = os::open(&to, d, Access::Update, Creation::Exclusive, false, false)?;
        io::copy(&mut from, &mut new)?;
        Ok(())
    }
    pub fn rename(&self, src: &[OsString], dest: &[OsString]) -> Result<()> {
        self.writable()?;
        let (p, n) = self.place(src, true)?;
        let (to, d) = self.parent(dest)?;
        let f = os::node(&p, n)?;
        os::move_to(&p, n, &f, &to, d, false)
    }
    pub fn link(&self, src: &[OsString], dest: &[OsString], symbolic: bool) -> Result<()> {
        self.writable()?;
        if !self.rights.links {
            return Err(deny());
        }
        let (p, n) = self.parent(src)?;
        let (to, d) = self.parent(dest)?;
        let f = os::node(&p, n)?;
        let m = f.metadata()?;
        if !(regular(&m) || symbolic && m.is_dir()) {
            return Err(deny());
        }
        if symbolic {
            let mut path = std::path::PathBuf::new();
            for _ in 1..dest.len() {
                path.push("..")
            }
            for part in src {
                path.push(part)
            }
            os::symbolic(&path, &to, d, m.is_dir())
        } else {
            os::link(&p, n, &to, d)
        }
    }
    fn secured(&self, path: &[OsString], write: bool) -> Result<File> {
        if !self.rights.permissions {
            return Err(deny());
        }
        if path.is_empty() {
            return self.walk(path);
        }
        let (p, n) = self.parent(path)?;
        os::secure(&p, n, write)
    }
    pub fn permissions(&self, path: &[OsString]) -> Result<Vec<u8>> {
        os::permissions(&self.secured(path, false)?)
    }
    pub fn set_permissions(&self, path: &[OsString], data: &[u8]) -> Result<()> {
        self.writable()?;
        os::set_permissions(&self.secured(path, true)?, data)
    }
    pub fn remove(&self, path: &[OsString], recycle: bool) -> Result<()> {
        if !(if recycle {
            self.rights.recycle
        } else {
            self.rights.delete
        }) {
            return Err(deny());
        }
        let (p, n) = self.place(path, true)?;
        let f = os::node(&p, n)?;
        if recycle {
            // The existing desktop recycling APIs accept text paths only.
            // Never delegate a tree or a link to an API that may recurse.
            if !regular(&f.metadata()?) {
                return Err(unsupported());
            }
            let text = n.to_str().ok_or_else(unsupported)?;
            crate::system::Dir::pinned(p)
                .trash(text)
                .map_err(|_| io::Error::other("recycle"))
        } else {
            os::remove(&p, n, &f)
        }
    }
    pub fn sync(&self, path: &[OsString]) -> Result<()> {
        self.walk(path)?.sync_all()
    }
}
impl Opened {
    pub fn publish(
        &mut self,
        root: &Root,
        dest: &[OsString],
        backup: Option<&[OsString]>,
        durable: bool,
        e: &mut Evidence,
    ) -> Result<()> {
        self.active()?;
        self.sealed = true;
        *e = Evidence {
            visible: Some(false),
            backup: Some(false),
            ..Default::default()
        };
        root.writable()?;
        if !Arc::ptr_eq(&self.serial, &root.serial) {
            return Err(deny());
        }
        let (stage, s) = self.temporary.as_ref().ok_or_else(invalid)?;
        let (to, d) = root.parent(dest)?;
        if os::identity(&to)? != os::identity(stage)? {
            return Err(deny());
        }
        let _guard = self.serial.lock().unwrap();
        let old = match os::node(&to, d) {
            Ok(f) if regular(&f.metadata()?) => Some(f),
            Ok(_) => return Err(deny()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        if durable {
            self.file.sync_all()?;
            e.file_synced = true;
        }
        if let Some(backup) = backup {
            let old = old
                .as_ref()
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            let (parent, b) = root.parent(backup)?;
            if os::identity(&parent)? != os::identity(stage)? || b == d {
                return Err(invalid());
            }
            if os::identity(old)? != os::identity(&os::node(&to, d)?)? {
                return Err(deny());
            }
            os::link(&to, d, &parent, b)?;
            e.backup = Some(true);
        }
        if let Some(old) = &old {
            if os::identity(old)? != os::identity(&os::node(&to, d)?)? {
                return Err(deny());
            }
        }
        // Windows refuses replacement while our own inspection handle is open.
        let replace = old.is_some();
        drop(old);
        os::move_to(stage, s, &self.file, &to, d, replace)?;
        self.temporary = None;
        e.visible = Some(true);
        if durable {
            to.sync_all()?;
            e.directory_synced = true
        }
        Ok(())
    }
}
impl Drop for Opened {
    fn drop(&mut self) {
        if let Some((dir, name)) = &self.temporary {
            let _ = os::remove(dir, name, &self.file);
        }
    }
}
