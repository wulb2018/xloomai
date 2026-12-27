use super::*;
use std::ffi::OsString;
use x_files::objects::{Access, Creation, Opened, Options, Rights, Target};

const RECOVERY: &str = "X-Recovery";
mod tree;
pub use tree::Tree;

/// Exactly one direct child. No traversal, listing, removal or handle escape.
#[derive(Clone, Copy)]
pub struct Leaf<'a> {
    pub directory: &'a Path,
    pub name: &'a str,
    pub max_bytes: u32,
}
struct Prepared {
    scope: Scope,
    root: Root,
    file: Option<Opened>,
}
fn options(name: &str, access: Access, creation: Creation) -> Options {
    Options {
        target: Target::Child(vec![name.into()]),
        access,
        creation,
        sparse: false,
    }
}
impl Leaf<'_> {
    fn prepare(&self, provider: Provider) -> io::Result<Prepared> {
        let (operation, access) = match provider {
            Provider::ReadFile => ("read-content", Access::Read),
            Provider::WriteFile => ("write-existing", Access::Update),
            Provider::CreateFile => ("create-new", Access::Update),
            _ => return Err(deny()),
        };
        if !valid(self.name)
            || self.name.contains(['/', '\\', ':'])
            || self.name.starts_with('.')
            || self.name.ends_with(['.', ' '])
            || !(1..=4 << 20).contains(&self.max_bytes)
        {
            return Err(deny());
        }
        let root = Root::directory(
            self.directory,
            Rights {
                write: access == Access::Update,
                ..Default::default()
            },
        )?;
        let directory = folder(&root, self.directory)?;
        let (file, id) = if provider == Provider::CreateFile {
            match root.info(&[self.name.into()]) {
                Err(e) if e.kind() == ErrorKind::NotFound => (None, "absent".to_owned()),
                _ => return Err(deny()),
            }
        } else {
            let f = root.open(options(self.name, access, Creation::Existing))?;
            if f.link_count()? != 1 {
                return Err(deny());
            }
            let id = identity(f.identity()?, f.metadata()?.created()?)?;
            (Some(f), id)
        };
        let scope = Scope {
            provider,
            operation,
            capability: "local-file-v1",
            object: digest(json!([self.name, id])),
            directory: Some(directory),
            limits: json!(["direct-child", self.max_bytes]),
            display: self.directory.join(self.name),
        };
        Ok(Prepared { scope, root, file })
    }
    pub(super) fn scope(&self, p: Provider) -> io::Result<Scope> {
        Ok(self.prepare(p)?.scope)
    }
}
impl Book {
    pub fn read_file(&self, n: i64, s: &Subject<'_>, leaf: &Leaf<'_>) -> io::Result<Vec<u8>> {
        self.validate(s)?;
        let p = leaf.prepare(Provider::ReadFile)?;
        let flight = self.enter(n, s, &p.scope)?;
        let mut file = p.file.ok_or_else(deny)?;
        let mut data = Vec::new();
        loop {
            if flight.stop.stopped() || file.link_count()? != 1 {
                return Err(deny());
            }
            let bytes = file.read_at(
                data.len() as u64,
                (leaf.max_bytes as usize + 1 - data.len()).min(65536),
            )?;
            if flight.stop.stopped() {
                return Err(deny());
            }
            if bytes.is_empty() {
                return Ok(data);
            }
            data.extend_from_slice(&bytes);
            if data.len() > leaf.max_bytes as usize {
                return Err(deny());
            }
        }
    }
    /// Writes the complete byte sequence to the approved object, or creates
    /// exclusively. No implicit upsert. Interrupted writes can be partial.
    pub fn write_file(
        &self,
        n: i64,
        s: &Subject<'_>,
        leaf: &Leaf<'_>,
        data: &[u8],
    ) -> io::Result<()> {
        self.validate(s)?;
        if !matches!(self.provider, Provider::WriteFile | Provider::CreateFile)
            || data.len() > leaf.max_bytes as usize
        {
            return Err(deny());
        }
        let p = leaf.prepare(self.provider)?;
        let flight = self.enter(n, s, &p.scope)?;
        if flight.stop.stopped() {
            return Err(deny());
        }
        let mut file = match p.file {
            Some(file) => file,
            None => p
                .root
                .open(options(leaf.name, Access::Update, Creation::Exclusive))?,
        };
        replace(&flight, &mut file, data)?;
        verify(&flight, &p.root, &[leaf.name.into()], &file)
    }

    /// Save a complete local copy before overwriting the approved object.
    /// The host must control the parent, recovery directory and other writers.
    /// A failure after publication may leave a partially updated original.
    pub fn write_file_backed_up(
        &self,
        n: i64,
        s: &Subject<'_>,
        leaf: &Leaf<'_>,
        data: &[u8],
    ) -> io::Result<PathBuf> {
        self.validate(s)?;
        if self.provider != Provider::WriteFile || data.len() > leaf.max_bytes as usize {
            return Err(deny());
        }
        let p = leaf.prepare(Provider::WriteFile)?;
        let flight = self.enter(n, s, &p.scope)?;
        self.backed_up(n, s, leaf, data, p, flight, Path::new(""))
    }
    fn backed_up(
        &self,
        n: i64,
        s: &Subject<'_>,
        leaf: &Leaf<'_>,
        data: &[u8],
        p: Prepared,
        flight: Flight<'_>,
        parent: &Path,
    ) -> io::Result<PathBuf> {
        let root = p.root;
        let source = [OsString::from(leaf.name)];
        let mut file = p.file.ok_or_else(deny)?;
        file.lock(true)?;
        verify(&flight, &root, &source, &file)?;
        let old = snapshot(&flight, &mut file, leaf.max_bytes)?;
        let dir = [OsString::from(RECOVERY)];
        match root.make(&dir) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
            result => result?,
        }
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| io::Error::other("backup name"))?;
        let nonce =
            base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, random);
        let stem = format!("{}-{nonce}", now()?);
        let stage = [dir[0].clone(), format!("{stem}.part").into()];
        let dest = [dir[0].clone(), format!("{stem}.bak").into()];
        let relative = parent.join(RECOVERY).join(&dest[1]);
        // Child walks each component relative to the held root, rejecting
        // symlinks/reparse points. Neither creation nor rename can replace.
        let mut copy = root.open(Options {
            target: Target::Child(stage.to_vec()),
            access: Access::Update,
            creation: Creation::Exclusive,
            sparse: false,
        })?;
        copy.lock(true)?;
        replace(&flight, &mut copy, &old)?;
        verify(&flight, &root, &stage, &copy)?;
        root.rename(&stage, &dest)?;
        let mut update = || -> io::Result<()> {
            // Ordinary Windows directory handles cannot FlushFileBuffers.
            // Both platforms require a successful file flush above.
            #[cfg(unix)]
            {
                root.sync(&dir)?;
                root.sync(&[])?;
            }
            verify(&flight, &root, &dest, &copy)?;
            if snapshot(&flight, &mut file, leaf.max_bytes)? != old {
                return Err(deny());
            }
            self.check(&self.lock()?.ledger, n, s, &p.scope)?;
            verify(&flight, &root, &source, &file)?;
            replace(&flight, &mut file, data)?;
            verify(&flight, &root, &source, &file)?;
            verify(&flight, &root, &dest, &copy)
        };
        update().map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", relative.display())))?;
        Ok(relative)
    }
}

fn active(flight: &Flight<'_>, f: &Opened) -> io::Result<()> {
    if flight.stop.stopped() || f.link_count()? != 1 {
        return Err(deny());
    }
    Ok(())
}
fn verify(flight: &Flight<'_>, root: &Root, path: &[OsString], f: &Opened) -> io::Result<()> {
    active(flight, f)?;
    if root.info(path)?.identity != Some(f.identity()?) {
        return Err(deny());
    }
    Ok(())
}
fn snapshot(flight: &Flight<'_>, f: &mut Opened, max: u32) -> io::Result<Vec<u8>> {
    let meta = f.metadata()?;
    if !meta.is_file() || meta.len() > u64::from(max) {
        return Err(deny());
    }
    let len = meta.len() as usize;
    let mut data = Vec::with_capacity(len);
    while data.len() < len {
        active(flight, f)?;
        let chunk = f.read_at(data.len() as u64, (len - data.len()).min(65536))?;
        if chunk.is_empty() {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        data.extend_from_slice(&chunk);
    }
    active(flight, f)?;
    if f.metadata()?.len() != meta.len() {
        return Err(deny());
    }
    Ok(data)
}
fn replace(flight: &Flight<'_>, file: &mut Opened, data: &[u8]) -> io::Result<()> {
    let mut pos = 0;
    while pos < data.len() {
        active(flight, file)?;
        pos += file.write(Some(pos as u64), &data[pos..data.len().min(pos + 65536)])?;
    }
    active(flight, file)?;
    file.resize(pos as u64)?;
    file.sync(true)
}
