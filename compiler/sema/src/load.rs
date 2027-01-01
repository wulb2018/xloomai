//! 读入源文件，组成包和模块（spec/modules.md 第 1 节）。

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use x_syntax::{ast, Diag};

use crate::pack::{self, Allow, AllowKey, Listen, SemVer, Source, Start};

pub type FileId = usize;
pub type ModId = usize;
pub type PkgId = usize;

pub struct SrcFile {
    /// 规范化后的绝对路径。
    pub path: PathBuf,
    /// 显示用的路径：在当前目录下时是相对路径，分隔符一律是 `/`。
    pub disp: String,
    pub test: bool,
    /// 源码（不含文件开头的 BOM）；读不了时是空的。
    pub src: String,
    pub ast: Option<ast::File>,
    /// 语法诊断，之后追加语义诊断。
    pub diags: Vec<Diag>,
    pub syntax_errors: bool,
    pub io_error: Option<String>,
    pub module: ModId,
}

pub struct Module {
    /// 模块全名，例如 `photo_tools.shapes`；单文件模块是文件名（不含 `.x`）。
    pub name: String,
    pub pkg: Option<PkgId>,
    pub files: Vec<FileId>,
}

pub struct DepLink {
    pub name: String,
    pub pkg: PkgId,
    pub line: u32,
}

pub struct Package {
    pub name: String,
    pub version: SemVer,
    pub root: PathBuf,
    pub pack_path: PathBuf,
    pub pack_disp: String,
    pub pack_diags: Vec<Diag>,
    pub deps: Vec<DepLink>,
    /// 包根到模块目录的各级目录名 → 模块。
    pub modules: HashMap<Vec<String>, ModId>,
    /// 清单里的 `allow net`、`allow key`、`listen`（net.md 第 3、4 节）。
    pub allows: Vec<Allow>,
    pub keys: Vec<AllowKey>,
    pub listens: Vec<Listen>,
    /// 清单里的 `start`（run.md 第 3 节）。
    pub start: Option<Start>,
    /// 根包：命令行给出的包（或者给出的文件所在的包），不是只作为依赖读进来的。
    pub is_root: bool,
}

pub struct World {
    pub cwd: PathBuf,
    pub files: Vec<SrcFile>,
    pub modules: Vec<Module>,
    pub packages: Vec<Package>,
    /// 用来代替磁盘上内容的文字：编辑器里打开着、还没有保存的文件（`x lsp`）。键是规范化后的绝对路径。
    pub overlay: HashMap<PathBuf, String>,
    pkg_by_root: HashMap<PathBuf, PkgId>,
    file_by_path: HashMap<PathBuf, FileId>,
    loading: Vec<PathBuf>,
    /// `x build` 事先解析好的依赖图：根包的目录 → 解析结果（`x_pack::resolve`）。
    pub resolved: HashMap<PathBuf, Rc<x_pack::Resolution>>,
    /// 读入了的标准库模块：`text` → 模块（spec/std.md 第 1 节）。
    pub std_mods: HashMap<String, ModId>,
    /// 正在读入的根包和它的依赖图。没有事先解析时，遇到第一个 git 依赖才去读锁文件（不联网、不改锁）。
    cur_root: PathBuf,
    cur_res: Option<Result<Rc<x_pack::Resolution>, String>>,
}

/// 去掉 Windows 规范路径的 `\\?\` 前缀，与命令行给出的路径写法一致，免得同一个目录被读入两次。
pub fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    p.to_path_buf()
}

/// 按词法规范化路径：去掉 `.`，消掉 `..`。不访问文件系统，也不解析符号链接。
pub fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn is_snake(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn hidden(p: &Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'))
}

impl World {
    pub fn new() -> World {
        let cwd = std::env::current_dir().map(|p| normalize(&p)).unwrap_or_default();
        World {
            cwd,
            files: Vec::new(),
            modules: Vec::new(),
            packages: Vec::new(),
            overlay: HashMap::new(),
            pkg_by_root: HashMap::new(),
            file_by_path: HashMap::new(),
            loading: Vec::new(),
            resolved: HashMap::new(),
            std_mods: HashMap::new(),
            cur_root: PathBuf::new(),
            cur_res: None,
        }
    }

    pub fn abs(&self, p: &Path) -> PathBuf {
        normalize(&self.cwd.join(p))
    }

    pub fn disp(&self, abs: &Path) -> String {
        let shown = abs.strip_prefix(&self.cwd).unwrap_or(abs);
        let s = shown.to_string_lossy().replace('\\', "/");
        if s.is_empty() {
            ".".into()
        } else {
            s
        }
    }

    /// 写进镜像的文件名（xir.md 13.12）：和放在哪台机器、哪个目录下编译无关。根包里的文件是 `./` 加相对
    /// 包根的路径，单文件程序是 `./` 加文件名；依赖的包前面加包名，标准库是 `std/模块.x`。
    pub fn source_name(&self, f: FileId) -> String {
        let file = &self.files[f];
        let tail = |p: &Path| p.to_string_lossy().replace('\\', "/");
        let name = || format!("./{}", file.path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default());
        if self.std_mods.values().any(|&m| m == file.module) {
            return format!("std/{}", &name()[2..]);
        }
        let Some(p) = self.modules[file.module].pkg.map(|p| &self.packages[p]) else { return name() };
        match file.path.strip_prefix(&p.root) {
            Ok(rel) if p.is_root => format!("./{}", tail(rel)),
            Ok(rel) => format!("{}/{}", p.name, tail(rel)),
            Err(_) => name(),
        }
    }

    pub fn file_id(&self, abs: &Path) -> Option<FileId> {
        self.file_by_path.get(abs).copied()
    }

    pub fn pkg_id(&self, root: &Path) -> Option<PkgId> {
        self.pkg_by_root.get(root).copied()
    }

    /// 从文件所在目录往上找 `x.pack`，返回包的根目录。
    pub fn find_pack_root(abs_file: &Path) -> Option<PathBuf> {
        let mut dir = abs_file.parent();
        while let Some(d) = dir {
            if d.join("x.pack").is_file() {
                return Some(d.to_path_buf());
            }
            dir = d.parent();
        }
        None
    }

    /// 读一个文件；编辑器里有没保存的内容时用那一份。
    fn read(&self, abs: &Path) -> std::io::Result<Vec<u8>> {
        match self.overlay.get(abs) {
            Some(s) => Ok(s.clone().into_bytes()),
            None => std::fs::read(abs),
        }
    }

    fn add_file(&mut self, abs: PathBuf, module: ModId) -> FileId {
        let disp = self.disp(&abs);
        let src = match self.read(&abs) {
            Err(e) => Err(format!("{disp}: cannot read: {e}")),
            Ok(bytes) => String::from_utf8(bytes).map_err(|_| format!("{disp}: not valid UTF-8 text")),
        };
        self.add_source(abs, disp, src, module)
    }

    fn add_source(&mut self, abs: PathBuf, disp: String, src: Result<String, String>, module: ModId) -> FileId {
        let name = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let test = x_syntax::is_test_file(&name);
        let mut file =
            SrcFile { path: abs.clone(), disp, test, src: String::new(), ast: None, diags: Vec::new(), syntax_errors: false, io_error: None, module };
        match src {
            Err(e) => file.io_error = Some(e),
            Ok(src) => {
                let parsed = x_syntax::parse_source_as(&src, test);
                file.syntax_errors = !parsed.diags.is_empty();
                file.diags = parsed.diags;
                file.ast = parsed.file;
                file.src = src.strip_prefix('\u{feff}').unwrap_or(&src).to_string();
            }
        }
        let id = self.files.len();
        self.files.push(file);
        self.file_by_path.insert(abs, id);
        id
    }

    /// 读入用到的标准库模块（`use std.名字`，名字在 [`crate::stdlib::SOURCES`] 里），包括标准库模块自己用到的。
    pub fn load_std(&mut self) {
        if !self.files.is_empty() && !self.std_mods.contains_key(crate::stdlib::METHODS) {
            self.add_std(crate::stdlib::METHODS);
        }
        let mut i = 0;
        while i < self.files.len() {
            let wanted: Vec<String> = match &self.files[i].ast {
                Some(ast) => ast
                    .uses
                    .iter()
                    .filter_map(|u| match u.path.as_slice() {
                        [a, b] if a.name == "std" && b.name != crate::stdlib::METHODS => Some(b.name.clone()),
                        _ => None,
                    })
                    // `reweave { replace self ... }` 的结果类型在 std.upgrade 里，没写 `use` 也要读入。
                    .chain(ast.reweaves.then(|| "upgrade".to_string()))
                    .collect(),
                None => Vec::new(),
            };
            for name in wanted {
                if !self.std_mods.contains_key(&name) {
                    self.add_std(&name);
                }
            }
            i += 1;
            // 测试里调用返回草稿的工具，得到的是 `testing.Draft`，没写 `use` 也要读入（testing.md 3.3）。
            if i == self.files.len() && !self.std_mods.contains_key("testing") && self.tests_drafts() {
                self.add_std("testing");
            }
        }
    }

    /// 有测试，也有返回 `Preview` 的工具。
    fn tests_drafts(&self) -> bool {
        use ast::{ItemKind, MemberKind};
        fn items(f: &SrcFile) -> impl Iterator<Item = &ItemKind> {
            f.ast.iter().flat_map(|a| &a.items).map(|i| &i.kind)
        }
        let preview = |t: &ast::Type| t.terms.iter().any(|t| t.path.last().is_some_and(|p| p.name == "Preview"));
        let drafts = |i: &ItemKind| match i {
            ItemKind::Strand(s) => s.members.iter().any(|m| matches!(&m.kind, MemberKind::Tool(t) if t.ret.as_ref().is_some_and(preview))),
            _ => false,
        };
        self.files.iter().any(|f| f.test && items(f).any(|i| matches!(i, ItemKind::Test(_)))) && self.files.iter().any(|f| items(f).any(drafts))
    }

    fn add_std(&mut self, name: &str) {
        let Some(src) = crate::stdlib::source(name) else { return };
        let m = self.modules.len();
        self.modules.push(Module { name: format!("std.{name}"), pkg: None, files: Vec::new() });
        let f = self.add_source(crate::stdlib::path(name), format!("std/{name}.x"), Ok(src.to_string()), m);
        self.modules[m].files.push(f);
        self.std_mods.insert(name.to_string(), m);
    }

    /// 这个模块是不是标准库里用 X 写的模块。
    pub fn is_std(&self, m: ModId) -> bool {
        self.std_mods.values().any(|&x| x == m)
    }

    /// 读入一个不在任何包里的文件，它自己是一个模块。
    pub fn load_single(&mut self, abs: &Path) -> FileId {
        if let Some(id) = self.file_id(abs) {
            return id;
        }
        let name = abs.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let m = self.modules.len();
        self.modules.push(Module { name, pkg: None, files: Vec::new() });
        let f = self.add_file(abs.to_path_buf(), m);
        self.modules[m].files.push(f);
        f
    }

    /// 读入根目录为 `root` 的包和它的全部依赖。返回 `None` 表示出现了循环依赖。
    pub fn load_package(&mut self, root: &Path) -> Option<PkgId> {
        // 先查"正在读入"：包在处理依赖之前就已经登记了，必须先判断是不是绕回了自己。
        if self.loading.iter().any(|r| r == root) {
            return None;
        }
        let top = self.loading.is_empty();
        if let Some(id) = self.pkg_id(root) {
            // 先作为依赖读进来、后来命令行又给出的包，也是根包。
            self.packages[id].is_root |= top;
            return Some(id);
        }
        if self.loading.is_empty() {
            // 根包：它和它的全部依赖共用一份依赖图。
            self.cur_root = root.to_path_buf();
            self.cur_res = self.resolved.get(root).map(|r| Ok(r.clone()));
        }
        self.loading.push(root.to_path_buf());

        let pack_path = root.join("x.pack");
        let pack_disp = self.disp(&pack_path);
        let (pack, mut pack_diags) = match self.read(&pack_path) {
            Err(e) => (None, vec![Diag::new("X0150", 1, 1, format!("cannot read the manifest: {e}"))]),
            Ok(bytes) => match String::from_utf8(bytes) {
                Err(_) => (None, vec![Diag::new("X0150", 1, 1, "the manifest is not valid UTF-8 text")]),
                Ok(src) => pack::parse(&src),
            },
        };
        let fallback = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "pack".into());
        let (name, version, deps, allows, keys, listens, start) = match &pack {
            Some(p) => (p.name.clone(), p.version, p.deps.clone(), p.allows.clone(), p.keys.clone(), p.listens.clone(), p.start.clone()),
            None => (fallback, SemVer { major: 0, minor: 0, patch: 0 }, Vec::new(), Vec::new(), Vec::new(), Vec::new(), None),
        };
        let id = self.packages.len();
        self.packages.push(Package {
            name: name.clone(),
            version,
            root: root.to_path_buf(),
            pack_path,
            pack_disp,
            pack_diags: Vec::new(),
            deps: Vec::new(),
            modules: HashMap::new(),
            allows,
            keys,
            listens,
            start,
            is_root: top,
        });
        self.pkg_by_root.insert(root.to_path_buf(), id);

        self.walk(id, root, Vec::new());

        let mut links = Vec::new();
        for d in deps {
            let (path, dep_root) = match &d.source {
                Source::Git(url) => match self.git_dep(root, &d.name) {
                    Ok(r) => (url.clone(), r),
                    Err(why) => {
                        pack_diags.push(
                            Diag::new("X0151", d.line, 1, format!("dependency `{}` comes from git ({url}), but {why}", d.name))
                                .hint("run `x build` or `x-pack` in the directory of the root package to download dependencies and write x.lock"),
                        );
                        continue;
                    }
                },
                Source::Path(p) => (p.clone(), normalize(&root.join(p))),
            };
            if !dep_root.join("x.pack").is_file() {
                pack_diags.push(
                    Diag::new("X0151", d.line, 1, format!("dependency `{}`: there is no x.pack in `{path}`", d.name))
                        .hint("the path is relative to the root of this package, the directory with x.pack"),
                );
                continue;
            }
            let Some(dep) = self.load_package(&dep_root) else {
                pack_diags.push(
                    Diag::new("X0152", d.line, 1, format!("dependency `{}` depends on this package again, directly or through others, which makes a cycle", d.name))
                        .hint("move what both packages need into a third package"),
                );
                continue;
            };
            let dp = &self.packages[dep];
            if dp.name != d.name {
                pack_diags.push(Diag::new(
                    "X0151",
                    d.line,
                    1,
                    format!("the package in `{path}` is named `{}`, not `{}`", dp.name, d.name),
                ));
                continue;
            }
            if let Some(req) = &d.req {
                if !req.accepts(dp.version) {
                    pack_diags.push(Diag::new(
                        "X0151",
                        d.line,
                        1,
                        format!("dependency `{}` needs version @{}, but {} was found", d.name, req.text, dp.version),
                    ));
                    continue;
                }
            }
            links.push(DepLink { name: d.name.clone(), pkg: dep, line: d.line });
        }
        let pkg = &mut self.packages[id];
        pkg.pack_diags = pack_diags;
        pkg.deps = links;
        self.loading.pop();
        Some(id)
    }

    /// git 依赖的目录：查根包的依赖图（spec/modules.md 1.4）。
    fn git_dep(&mut self, parent: &Path, name: &str) -> Result<PathBuf, String> {
        if self.cur_res.is_none() {
            let root = self.cur_root.clone();
            self.cur_res = Some(if root.join("x.lock").is_file() {
                let local = x_pack::Options { offline: true, locked: true, ..Default::default() };
                x_pack::resolve(&root, local).map(Rc::new).map_err(|e| format!("the locked version cannot be read: {e:#}"))
            } else {
                Err("it is not downloaded yet (the root package has no x.lock)".into())
            });
        }
        match self.cur_res.as_ref().expect("set just now") {
            Err(why) => Err(why.clone()),
            Ok(res) => match res.dependency(parent, name) {
                Some(p) => Ok(normalize(&plain(p))),
                None => Err("it is not in the dependency graph (is x.lock out of date?)".into()),
            },
        }
    }

    fn walk(&mut self, pkg: PkgId, dir: &Path, rel: Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        let xs: Vec<PathBuf> =
            entries.iter().filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "x")).cloned().collect();
        if !xs.is_empty() {
            let pname = self.packages[pkg].name.clone();
            let name = if rel.is_empty() { pname } else { format!("{pname}.{}", rel.join(".")) };
            let m = self.modules.len();
            self.modules.push(Module { name, pkg: Some(pkg), files: Vec::new() });
            for x in xs {
                let f = self.add_file(normalize(&x), m);
                self.modules[m].files.push(f);
            }
            if let Some(bad) = rel.iter().find(|s| !is_snake(s)) {
                let first = self.modules[m].files[0];
                self.files[first].diags.push(
                    Diag::new("X0153", 1, 1, format!("directory name `{bad}` is not snake_case, so it cannot be a module name"))
                        .hint("the directory of a module can only use lowercase letters, digits and underscores, and starts with a lowercase letter"),
                );
            }
            self.packages[pkg].modules.insert(rel.clone(), m);
        }
        for sub in entries.iter().filter(|p| p.is_dir()) {
            if hidden(sub) || sub.join("x.pack").is_file() {
                continue;
            }
            let mut r = rel.clone();
            r.push(sub.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            self.walk(pkg, sub, r);
        }
    }
}

impl Default for World {
    fn default() -> Self {
        World::new()
    }
}
