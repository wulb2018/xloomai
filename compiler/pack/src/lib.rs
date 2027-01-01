//! T2。每个根包独立解析依赖图，只有整图成功后才发布锁文件。
mod git;
mod lock;
pub mod manifest;
pub use manifest::{parse, Depend, Pack, Revision, SemVer, Source, VerReq};

use anyhow::{bail, ensure, Context, Result};
use lock::Lock;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Default, Debug, Clone, Copy)]
pub struct Options {
    /// 禁止创建或更改 x.lock。
    pub locked: bool,
    /// 只使用已经锁定、已下载的 Git 依赖。
    pub offline: bool,
    /// 重新解析所有 Git 选择器。
    pub update: bool,
}

#[derive(Debug)]
pub struct Package {
    pub manifest: Pack,
    pub root: PathBuf,
    pub dependencies: BTreeMap<String, PathBuf>,
    /// Git 仓库内的子包也保留所属的提交号。
    pub commit: Option<String>,
}

#[derive(Debug)]
pub struct Resolution {
    pub root: PathBuf,
    pub packages: BTreeMap<PathBuf, Package>,
}

impl Resolution {
    /// parent 可以是未规范化的路径，返回值是实际包目录。
    pub fn dependency(&self, parent: &Path, name: &str) -> Option<&Path> {
        self.packages
            .get(&parent.canonicalize().ok()?)?
            .dependencies
            .get(name)
            .map(PathBuf::as_path)
    }
}

fn read(dir: &Path) -> Result<Pack> {
    let path = dir.join("x.pack");
    let src =
        fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
    let (pack, diags) = parse(&src);
    if !diags.is_empty() {
        let messages = diags
            .iter()
            .map(|d| {
                format!(
                    "{}:{}:{} {} {}",
                    path.display(),
                    d.line,
                    d.col,
                    d.code,
                    d.message
                )
            })
            .collect::<Vec<_>>();
        bail!("{}", messages.join("\n"))
    }
    pack.context("X0150 missing `pack` line")
}

struct Resolver {
    options: Options,
    cache: PathBuf,
    old: Lock,
    new: Lock,
    visiting: BTreeSet<PathBuf>,
    packages: BTreeMap<PathBuf, Package>,
    fetched: BTreeMap<(String, Revision, Option<String>), (PathBuf, String)>,
}

#[derive(Clone)]
struct Snapshot {
    root: PathBuf,
    commit: String,
}

impl Resolver {
    fn visit(&mut self, root: PathBuf, id: &str, origin: Option<Snapshot>) -> Result<()> {
        if self.packages.contains_key(&root) {
            return Ok(());
        }
        ensure!(
            self.visiting.insert(root.clone()),
            "X0152 dependency cycle: {id} leads back to {}",
            root.display()
        );
        let manifest = read(&root)?;
        let mut dependencies = BTreeMap::new();
        let mut deps = manifest.deps.iter().collect::<Vec<_>>();
        deps.sort_by_key(|d| &d.name);
        for d in deps {
            let key = if id.is_empty() {
                d.name.clone()
            } else {
                format!("{id}.{}", d.name)
            };
            let path = self
                .edge(&root, &key, d, origin.as_ref())
                .with_context(|| {
                    format!(
                        "{}:{}:1 resolving dependency {}",
                        root.join("x.pack").display(),
                        d.line,
                        key
                    )
                })?;
            dependencies.insert(d.name.clone(), path);
        }
        self.visiting.remove(&root);
        self.packages.insert(
            root.clone(),
            Package {
                manifest,
                root,
                dependencies,
                commit: origin.map(|s| s.commit),
            },
        );
        Ok(())
    }

    fn edge(
        &mut self,
        parent: &Path,
        key: &str,
        d: &Depend,
        origin: Option<&Snapshot>,
    ) -> Result<PathBuf> {
        let (path, snapshot) = match &d.source {
            Source::Path(p) => {
                ensure!(!p.is_empty(), "X0151 the path cannot be empty");
                if origin.is_some() {
                    ensure!(
                        Path::new(p).is_relative(),
                        "X0151 a path dependency of a Git package must be a relative path"
                    );
                }
                let path = parent
                    .join(p)
                    .canonicalize()
                    .with_context(|| format!("X0151 cannot find path {p}"))?;
                if let Some(s) = origin {
                    ensure!(
                        path.starts_with(&s.root),
                        "X0151 a path dependency of a Git package leaves the repository"
                    );
                }
                ensure!(
                    path.join("x.pack").is_file(),
                    "X0151 there is no `x.pack` in {p}"
                );
                (path, origin.cloned())
            }
            Source::Git(url) => {
                let pin = if self.options.update {
                    None
                } else {
                    self.old.pinned(key, d)?
                };
                ensure!(
                    !self.options.locked || pin.is_some(),
                    "X0151 `--locked` needs a matching commit id"
                );
                let source =
                    git::source(parent, url, origin.is_some()).context("X0151 invalid Git URL")?;
                let request = (source.clone(), d.revision.clone(), pin.map(str::to_owned));
                let (path, commit) = if let Some(item) = self.fetched.get(&request) {
                    item.clone()
                } else {
                    let result =
                        git::checkout(&self.cache, &source, &d.revision, pin, self.options.offline)
                            .context("X0151 cannot fetch the Git dependency")?;
                    self.fetched.insert(request, result.clone());
                    result
                };
                (path.clone(), Some(Snapshot { root: path, commit }))
            }
        };
        self.visit(path.clone(), key, snapshot)?;
        let dep = &self.packages[&path];
        ensure!(
            dep.manifest.name == d.name,
            "X0151 expected package {}, found {}",
            d.name,
            dep.manifest.name
        );
        if let Some(req) = &d.req {
            ensure!(
                req.accepts(dep.manifest.version),
                "X0151 expected @{}, found version {}",
                req.text,
                dep.manifest.version
            );
        }
        self.new.add(
            key.to_owned(),
            d,
            &dep.manifest,
            if matches!(d.source, Source::Git(_)) {
                dep.commit.as_deref()
            } else {
                None
            },
        )?;
        Ok(path)
    }
}

/// 输入包根目录或 x.pack。返回的目录可直接交给模块加载器。
pub fn resolve(input: &Path, options: Options) -> Result<Resolution> {
    ensure!(
        !options.update || !(options.locked || options.offline),
        "`--update` cannot be used with `--locked` or `--offline`"
    );
    let path = input
        .canonicalize()
        .with_context(|| format!("cannot find {}", input.display()))?;
    let root = if path.is_file() && path.file_name().is_some_and(|n| n == "x.pack") {
        path.parent().unwrap().to_owned()
    } else {
        path
    };
    ensure!(
        root.join("x.pack").is_file(),
        "there is no `x.pack` in {}",
        root.display()
    );
    let lock_path = root.join("x.lock");
    let cache = root.join(".x");
    ensure!(
        !cache.is_symlink() && !lock_path.is_symlink(),
        "the package cache and the lock file cannot be symbolic links"
    );
    // x check 等只读入口无需创建缓存或抢占写锁。缓存目录和锁文件都原子发布。
    let _writer = if options.locked && options.offline {
        None
    } else {
        // 几个程序可能同时第一次编译这个包，别人先建好了也行。
        match fs::create_dir(&cache) {
            Ok(()) => fs::write(cache.join(".gitignore"), "*\n")?,
            Err(_) if cache.is_dir() => {}
            Err(e) => return Err(e).context("cannot create the package cache directory `.x`"),
        }
        let file = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(cache.join("resolve.lock"))?;
        // 同一个包可能同时在编译和测试。等前一个做完，下载可能很久，所以说一声。
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => {
                eprintln!(
                    "waiting for another program to resolve the dependencies of {}",
                    root.display()
                );
                file.lock().context("cannot wait for the dependency lock")?;
            }
            Err(fs::TryLockError::Error(e)) => {
                return Err(e).context("cannot lock dependency resolution");
            }
        }
        Some(file)
    };
    let (old, text) = Lock::read(&lock_path).context("cannot read x.lock")?;
    ensure!(
        !options.locked || text.is_some(),
        "`--locked` needs an x.lock file"
    );
    let mut resolver = Resolver {
        options,
        cache,
        old,
        new: Lock::default(),
        packages: BTreeMap::new(),
        visiting: BTreeSet::new(),
        fetched: BTreeMap::new(),
    };
    resolver.visit(root.clone(), "", None)?;
    resolver
        .new
        .save(&lock_path, text.as_deref(), options.locked)?;
    Ok(Resolution {
        root,
        packages: resolver.packages,
    })
}
