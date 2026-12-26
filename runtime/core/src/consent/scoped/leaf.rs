use super::*;
use x_files::objects::{Access, Creation, Opened, Options, Rights, Target};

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
        let mut pos = 0;
        while pos < data.len() {
            if flight.stop.stopped() || file.link_count()? != 1 {
                return Err(deny());
            }
            pos += file.write(Some(pos as u64), &data[pos..data.len().min(pos + 65536)])?;
        }
        if flight.stop.stopped() || file.link_count()? != 1 {
            return Err(deny());
        }
        file.resize(pos as u64)?;
        file.sync(true)?;
        if flight.stop.stopped()
            || file.link_count()? != 1
            || p.root.info(&[leaf.name.into()])?.identity != Some(file.identity()?)
        {
            return Err(deny());
        }
        Ok(())
    }
}
