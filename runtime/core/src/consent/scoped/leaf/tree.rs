use super::*;

/// A host-verified project root. Relative names are checked on every call.
#[derive(Clone, Copy)]
pub struct Tree<'a> {
    pub directory: &'a Path,
    pub project: &'a str,
    pub max_bytes: u32,
}
fn component(name: &str) -> io::Result<()> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    if !valid(name)
        || name.starts_with('.')
        || name.ends_with(['.', ' '])
        || name.contains(['\\', ':', '<', '>', '"', '|', '?', '*', '~'])
        || name.eq_ignore_ascii_case(RECOVERY)
        || matches!(
            stem.as_str(),
            "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
        )
        || port
            .is_some_and(|p| matches!(p.as_bytes(), [b'0'..=b'9']) || matches!(p, "¹" | "²" | "³"))
    {
        return Err(deny());
    }
    Ok(())
}
impl Tree<'_> {
    fn resolve(&self, provider: Provider) -> io::Result<(Root, Scope)> {
        let (write, operation) = match provider {
            Provider::ReadTree => (false, "read-tree"),
            Provider::WriteTree => (true, "create-or-backup-tree"),
            _ => return Err(deny()),
        };
        let path = self.directory;
        // Reject UNC and device prefixes before even probing metadata.
        #[cfg(windows)]
        {
            use std::path::{Component, Prefix};
            if !matches!(path.components().next(), Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            {
                return Err(deny());
            }
        }
        if !valid(self.project)
            || !(1..=65536).contains(&self.max_bytes)
            || !path.is_absolute()
            || path.parent().is_none()
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(deny());
        }
        // Host controls the ancestors. Reject even pre-existing aliases to recovery.
        for parent in path.ancestors() {
            if let Some(name) = parent.file_name() {
                let name = name.to_str().ok_or_else(deny)?;
                if name.eq_ignore_ascii_case(RECOVERY)
                    || name.contains('~')
                    || name.ends_with(['.', ' '])
                {
                    return Err(deny());
                }
            }
            let m = std::fs::symlink_metadata(parent)?;
            if !m.is_dir() {
                return Err(deny());
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if m.file_attributes() & 0x400 != 0 {
                    return Err(deny());
                }
            }
        }
        let root = Root::directory(
            path,
            Rights {
                write,
                ..Default::default()
            },
        )?;
        let key = folder(&root, path)?;
        let scope = Scope {
            provider,
            operation,
            capability: "local-tree-v1",
            object: digest(json!([key, self.project])),
            directory: Some(key),
            limits: json!([self.project, self.max_bytes]),
            display: path.to_owned(),
        };
        Ok((root, scope))
    }
    pub(in crate::consent::scoped) fn scope(&self, provider: Provider) -> io::Result<Scope> {
        Ok(self.resolve(provider)?.1)
    }
}
struct TargetFile<'a> {
    root: Root,
    scope: Scope,
    name: &'a str,
    parent: PathBuf,
    flight: Flight<'a>,
}
impl Book {
    fn tree_target<'a>(
        &'a self,
        n: i64,
        s: &Subject<'_>,
        tree: &Tree<'_>,
        relative: &'a str,
        provider: Provider,
    ) -> io::Result<TargetFile<'a>> {
        self.validate(s)?;
        if self.provider != provider || relative.len() > 4096 {
            return Err(deny());
        }
        let mut parts = relative.split('/').collect::<Vec<_>>();
        if parts.len() > 256 {
            return Err(deny());
        }
        for name in &parts {
            component(name)?;
        }
        let name = parts.pop().ok_or_else(deny)?;
        let (root, scope) = tree.resolve(provider)?;
        let flight = self.enter(n, s, &scope)?;
        let names: Vec<OsString> = parts.iter().map(OsString::from).collect();
        let root = root.subdirectory(&names)?;
        if flight.stop.stopped() {
            return Err(deny());
        }
        Ok(TargetFile {
            root,
            scope,
            name,
            parent: names.iter().collect(),
            flight,
        })
    }
    pub fn read_tree(
        &self,
        n: i64,
        s: &Subject<'_>,
        tree: &Tree<'_>,
        relative: &str,
    ) -> io::Result<Vec<u8>> {
        let t = self.tree_target(n, s, tree, relative, Provider::ReadTree)?;
        let mut f = t
            .root
            .open(options(t.name, Access::Read, Creation::Existing))?;
        let data = snapshot(&t.flight, &mut f, tree.max_bytes)?;
        verify(&t.flight, &t.root, &[t.name.into()], &f)?;
        Ok(data)
    }
    pub fn create_tree_file(
        &self,
        n: i64,
        s: &Subject<'_>,
        tree: &Tree<'_>,
        relative: &str,
        data: &[u8],
    ) -> io::Result<()> {
        if data.len() > tree.max_bytes as usize {
            return Err(deny());
        }
        let t = self.tree_target(n, s, tree, relative, Provider::WriteTree)?;
        let mut f = t
            .root
            .open(options(t.name, Access::Update, Creation::Exclusive))?;
        replace(&t.flight, &mut f, data)?;
        verify(&t.flight, &t.root, &[t.name.into()], &f)
    }
    pub fn write_tree_backed_up(
        &self,
        n: i64,
        s: &Subject<'_>,
        tree: &Tree<'_>,
        relative: &str,
        data: &[u8],
    ) -> io::Result<PathBuf> {
        if data.len() > tree.max_bytes as usize {
            return Err(deny());
        }
        let t = self.tree_target(n, s, tree, relative, Provider::WriteTree)?;
        let f = t
            .root
            .open(options(t.name, Access::Update, Creation::Existing))?;
        let leaf = Leaf {
            directory: tree.directory,
            name: t.name,
            max_bytes: tree.max_bytes,
        };
        self.backed_up(
            n,
            s,
            &leaf,
            data,
            Prepared {
                scope: t.scope,
                root: t.root,
                file: Some(f),
            },
            t.flight,
            &t.parent,
        )
    }
}
