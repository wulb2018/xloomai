//! X 语言语义分析（M2）：包与模块、`use`、名字解析（`spec/modules.md`），
//! 以及类型与效应检查（`spec/types.md`）。

pub mod builtin;
pub mod check;
pub mod exhaust;
mod habits;
pub mod load;
pub mod netperm;
pub mod start;
pub mod pack;
pub mod prelude;
pub mod resolve;
pub mod stale;
pub mod stdlib;
pub mod ty;
pub mod typed;
pub mod undo;
pub mod waits;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use x_syntax::Diag;

use load::{FileId, PkgId, World};

/// 一条诊断和它所在的文件。
#[derive(Debug, Clone)]
pub struct FileDiag {
    /// 规范化后的绝对路径。
    pub path: PathBuf,
    /// 显示用的路径。
    pub file: String,
    pub diag: Diag,
}

pub struct Report {
    /// 检查了多少个 `.x` 文件。
    pub files: usize,
    /// 按文件、行、列排序。
    pub diags: Vec<FileDiag>,
    /// 读不了的文件（不存在、不是 UTF-8 等）。
    pub io_errors: Vec<String>,
}

fn hidden(p: &Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'))
}

fn walk(dir: &Path, xs: &mut BTreeSet<PathBuf>, packs: &mut BTreeSet<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = load::normalize(&e.path());
        if p.is_dir() {
            if !hidden(&p) {
                walk(&p, xs, packs);
            }
        } else if p.extension().is_some_and(|x| x == "x") {
            xs.insert(p);
        } else if p.file_name().is_some_and(|n| n == "x.pack") {
            packs.insert(p);
        }
    }
}

/// 检查一份生成的独立模块，不解析当前目录的包或读写文件。
pub fn check_generated(src: String) -> Vec<Diag> {
    let mut world = World::new();
    let path = world.abs(Path::new("generated.x"));
    world.overlay.insert(path.clone(), src);
    let file = world.load_single(&path);
    world.load_std();
    analyze(&mut world, Level::Types);
    std::mem::take(&mut world.files[file].diags)
}

/// 分析做到哪一步。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// 包、模块、`use` 和名字解析。
    Names,
    /// 再加上类型与效应检查。
    Types,
    /// 语言服务器用：有错误也分析，不报告名字和类型的错误。
    Lenient,
}

/// 检查一组文件和目录（`x check`）。目录递归查找 `.x` 文件和 `x.pack`。
///
/// 包里的文件会连同整个包和它的依赖一起读入；只报告选中的文件里的诊断。
pub fn check_paths(paths: &[&str]) -> Result<Report, String> {
    check_paths_at(paths, Level::Types)
}

/// 同 [`check_paths`]，但只做到 `level` 为止。
pub fn check_paths_at(paths: &[&str], level: Level) -> Result<Report, String> {
    Ok(load_program_at(paths, level, None)?.report)
}

/// 读入、检查后的整个程序：降级（M3）从这里开始。
pub struct Program {
    pub world: World,
    /// 每个模块的名字表；有错误、没有分析的模块是 `None`。
    pub tables: Vec<Option<resolve::ModTable>>,
    /// 类型检查的结果（typed.rs）。
    pub typed: typed::Typed,
    /// 和 `check_paths` 相同的报告。
    pub report: Report,
    /// 命令行选中的文件（按路径排序）。
    pub selected: Vec<FileId>,
}

impl Program {
    /// 报告里没有、却让程序不能降级的错误：没选中的文件里的，还有依赖里的（spec/modules.md 第 6 节）。
    ///
    /// 降级、编译、运行测试之前要先看这个：有名字错误的包没有做类型检查，照样降级会悄悄产出错的代码。
    /// 只在报告本身没有错误时才需要看，不然同一个错误会报两遍。
    pub fn hidden_errors(&self) -> Vec<FileDiag> {
        let w = &self.world;
        let selected: BTreeSet<FileId> = self.selected.iter().copied().collect();
        let mut out = Vec::new();
        for (_, file) in w.files.iter().enumerate().filter(|(f, file)| !w.is_std(file.module) && !selected.contains(f)) {
            out.extend(file.diags.iter().filter(|d| !d.is_warning()).map(|d| FileDiag { path: file.path.clone(), file: file.disp.clone(), diag: d.clone() }));
        }
        for pk in &w.packages {
            out.extend(pk.pack_diags.iter().filter(|d| !d.is_warning()).map(|d| FileDiag { path: pk.pack_path.clone(), file: pk.pack_disp.clone(), diag: d.clone() }));
        }
        out.sort_by(|a, b| (&a.file, a.diag.line, a.diag.col).cmp(&(&b.file, b.diag.line, b.diag.col)));
        out
    }
}

/// 读入并做完类型检查。不联网，也不改锁文件：git 依赖只用 `x.lock` 已经锁定、已经下载的版本。
pub fn load_program(paths: &[&str]) -> Result<Program, String> {
    load_program_at(paths, Level::Types, None)
}

/// 同 [`load_program`]，但读入之前，每个根包先用 `options` 解析一次依赖（`x_pack::resolve`：可能下载
/// git 依赖、写 `x.lock`）。`x build` 用它。解析失败时返回完整的出错原因。
pub fn load_program_resolved(paths: &[&str], options: x_pack::Options) -> Result<Program, String> {
    load_program_at(paths, Level::Types, Some(options))
}

fn load_program_at(paths: &[&str], level: Level, resolve: Option<x_pack::Options>) -> Result<Program, String> {
    load_with(paths, level, resolve, HashMap::new())
}

/// 同 [`load_program`]，但 `overlay` 里的文件用给出的文字，不读磁盘（`x lsp`：编辑器里还没保存的内容）。
pub fn load_program_overlay(paths: &[&str], overlay: HashMap<PathBuf, String>) -> Result<Program, String> {
    load_with(paths, Level::Types, None, overlay)
}

/// 给补全、悬停、跳转用（`x lsp`）：代码正写到一半，有语法错误、名字错误时也尽量往下分析。
/// 只有 `world`、`tables`、`typed` 有意义，报告里没有名字和类型的诊断。
pub fn load_program_lenient(paths: &[&str], overlay: HashMap<PathBuf, String>) -> Result<Program, String> {
    load_with(paths, Level::Lenient, None, overlay)
}

fn load_with(paths: &[&str], level: Level, resolve: Option<x_pack::Options>, overlay: HashMap<PathBuf, String>) -> Result<Program, String> {
    let mut w = World::new();
    w.overlay = overlay;
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut explicit: BTreeSet<PathBuf> = BTreeSet::new();
    let mut xs: BTreeSet<PathBuf> = BTreeSet::new();
    let mut packs: BTreeSet<PathBuf> = BTreeSet::new();
    for p in paths {
        let abs = w.abs(Path::new(p));
        if abs.is_dir() {
            walk(&abs, &mut xs, &mut packs);
            dirs.push(abs);
        } else if abs.is_file() || w.overlay.contains_key(&abs) {
            explicit.insert(abs.clone());
            xs.insert(abs);
        } else {
            return Err(format!("{p}: no such file or directory"));
        }
    }

    if let Some(options) = resolve {
        let roots: BTreeSet<PathBuf> =
            xs.iter().filter_map(|x| World::find_pack_root(x)).chain(packs.iter().filter_map(|p| p.parent().map(Path::to_path_buf))).collect();
        for root in roots {
            let res = x_pack::resolve(&root, options).map_err(|e| format!("{}: could not resolve the dependencies: {e:#}", w.disp(&root)))?;
            w.resolved.insert(root, std::rc::Rc::new(res));
        }
    }

    for x in &xs {
        if let Some(root) = World::find_pack_root(x) {
            w.load_package(&root);
        }
        if w.file_id(x).is_none() {
            w.load_single(x);
        }
    }
    for p in &packs {
        if let Some(root) = p.parent() {
            w.load_package(root);
        }
    }

    w.load_std();
    let (tables, typed) = analyze(&mut w, level);

    let selected = |path: &Path| explicit.contains(path) || dirs.iter().any(|d| path.starts_with(d));
    let mut chosen: Vec<FileId> = (0..w.files.len()).filter(|&f| selected(&w.files[f].path)).collect();
    chosen.sort_by(|&a, &b| w.files[a].path.cmp(&w.files[b].path));
    let mut diags = Vec::new();
    let mut io_errors = Vec::new();
    let mut touched: BTreeSet<PkgId> = BTreeSet::new();
    for f in &w.files {
        // 标准库自己的错误是编译器的 bug，总是报出来。
        if w.is_std(f.module) {
            for d in &f.diags {
                diags.push(FileDiag { path: f.path.clone(), file: f.disp.clone(), diag: d.clone() });
            }
            continue;
        }
        if !selected(&f.path) {
            continue;
        }
        if let Some(pk) = w.modules[f.module].pkg {
            touched.insert(pk);
        }
        if let Some(e) = &f.io_error {
            io_errors.push(e.clone());
        }
        for d in &f.diags {
            diags.push(FileDiag { path: f.path.clone(), file: f.disp.clone(), diag: d.clone() });
        }
    }
    for (id, pk) in w.packages.iter().enumerate() {
        if touched.contains(&id) || selected(&pk.pack_path) {
            for d in &pk.pack_diags {
                diags.push(FileDiag { path: pk.pack_path.clone(), file: pk.pack_disp.clone(), diag: d.clone() });
            }
        }
    }
    // 只检查包里的某个文件时，包里别的文件的语法错误也要报：有它们在，整个包都不做名字解析
    // （spec/modules.md 第 6 节），不报出来的话，用户会误以为名字都没问题。
    for &id in &touched {
        for &m in w.packages[id].modules.values() {
            for &f in &w.modules[m].files {
                let file = &w.files[f];
                if selected(&file.path) || !(file.syntax_errors || file.io_error.is_some()) {
                    continue;
                }
                if let Some(e) = &file.io_error {
                    io_errors.push(e.clone());
                }
                for d in &file.diags {
                    diags.push(FileDiag { path: file.path.clone(), file: file.disp.clone(), diag: d.clone() });
                }
            }
        }
    }
    diags.sort_by(|a, b| (&a.file, a.diag.line, a.diag.col).cmp(&(&b.file, b.diag.line, b.diag.col)));
    let report = Report { files: xs.len(), diags, io_errors };
    Ok(Program { world: w, tables, typed, report, selected: chosen })
}

/// 对读入的所有包和单文件模块做名字解析和类型检查，把诊断追加到各个文件上。
fn analyze(w: &mut World, level: Level) -> (Vec<Option<resolve::ModTable>>, typed::Typed) {
    let mut typed = typed::Typed::default();
    if level == Level::Lenient {
        let mut skip = Vec::new();
        let tables: Vec<Option<resolve::ModTable>> = (0..w.modules.len()).map(|m| Some(resolve::build_table(w, m, &mut skip))).collect();
        let cx = check::Ctx::new(w, &tables);
        for f in 0..w.files.len() {
            typed.merge(check::check_file_typed(&cx, f).1);
        }
        drop(cx);
        return (tables, typed);
    }
    // 包本身干净：所有文件都读得出、没有语法错误，包清单没有问题，依赖也都干净。
    let mut clean: HashMap<PkgId, bool> = HashMap::new();
    fn pkg_clean(w: &World, p: PkgId, memo: &mut HashMap<PkgId, bool>) -> bool {
        if let Some(&c) = memo.get(&p) {
            return c;
        }
        memo.insert(p, false);
        let pk = &w.packages[p];
        let own = pk.pack_diags.is_empty()
            && pk.modules.values().all(|&m| w.modules[m].files.iter().all(|&f| file_clean(w, f)));
        let c = own && pk.deps.iter().all(|d| pkg_clean(w, d.pkg, memo));
        memo.insert(p, c);
        c
    }
    fn file_clean(w: &World, f: FileId) -> bool {
        let file = &w.files[f];
        file.io_error.is_none() && !file.syntax_errors && file.ast.is_some()
    }

    let mut tables: Vec<Option<resolve::ModTable>> = Vec::with_capacity(w.modules.len());
    let mut out: Vec<(FileId, Diag)> = Vec::new();
    let mut pack_out: Vec<(PkgId, Diag)> = Vec::new();
    for m in 0..w.modules.len() {
        let ok = match w.modules[m].pkg {
            Some(p) => pkg_clean(w, p, &mut clean),
            None => w.modules[m].files.iter().all(|&f| file_clean(w, f)),
        };
        tables.push(ok.then(|| resolve::build_table(w, m, &mut out)));
    }
    for m in 0..w.modules.len() {
        if tables[m].is_none() {
            continue;
        }
        for &f in &w.modules[m].files {
            for d in resolve::resolve_file(w, &tables, f) {
                out.push((f, d));
            }
        }
    }

    // 类型检查只在包（连同依赖）没有名字错误时进行（spec/modules.md 第 6 节）。
    // X0162（循环导入）、X0174（未使用的 use）不影响类型。
    if level == Level::Types {
        let mut bad = vec![false; w.files.len()];
        for (f, d) in &out {
            if d.code != "X0162" && d.code != "X0174" {
                bad[*f] = true;
            }
        }
        fn pkg_typed(w: &World, p: PkgId, bad: &[bool], memo: &mut HashMap<PkgId, bool>) -> bool {
            if let Some(&c) = memo.get(&p) {
                return c;
            }
            memo.insert(p, false);
            let pk = &w.packages[p];
            let own = pk.modules.values().all(|&m| w.modules[m].files.iter().all(|&f| !bad[f]));
            let c = own && pk.deps.iter().all(|d| pkg_typed(w, d.pkg, bad, memo));
            memo.insert(p, c);
            c
        }
        let mut memo = HashMap::new();
        let mut checked = Vec::new();
        let cx = check::Ctx::new(w, &tables);
        for m in 0..w.modules.len() {
            if tables[m].is_none() {
                continue;
            }
            let ok = match w.modules[m].pkg {
                Some(p) => pkg_typed(w, p, &bad, &mut memo),
                None => w.modules[m].files.iter().all(|&f| !bad[f]),
            };
            if !ok {
                continue;
            }
            for &f in &w.modules[m].files {
                let (ds, t) = check::check_file_typed(&cx, f);
                typed.merge(t);
                checked.push(f);
                for d in ds {
                    out.push((f, d));
                }
            }
        }
        out.extend(check::check_instances(&cx, &typed));
        let (may_wait, trial_fields, touched, ds) = waits::analyze(w, &typed, &checked);
        typed.may_wait = may_wait;
        typed.trial_fields = trial_fields;
        typed.changes = waits::changes(&touched);
        typed.act_fields = undo::act_fields(w, &typed, &checked, &touched);
        out.extend(ds);
        out.extend(stale::analyze(w, &typed, &checked));
        // 网络权限和 listen（net.md 第 3、4 节）。
        let (fds, pds) = netperm::check(w, &mut check::Query::new(&cx), &checked);
        out.extend(fds);
        pack_out = pds;
        pack_out.extend(start::check(w, &mut check::Query::new(&cx), &checked));
    }
    for (f, d) in out {
        w.files[f].diags.push(d);
    }
    for (p, d) in pack_out {
        w.packages[p].pack_diags.push(d);
    }

    // 依赖本身有错误时，在依赖它的包的 x.pack 上说明（spec/modules.md 1.4）。
    let counts: Vec<usize> = (0..w.packages.len())
        .map(|p| {
            let pk = &w.packages[p];
            pk.pack_diags.iter().filter(|d| !d.is_warning()).count()
                + pk.modules.values().flat_map(|&m| &w.modules[m].files).map(|&f| w.files[f].diags.iter().filter(|d| !d.is_warning()).count() + usize::from(w.files[f].io_error.is_some())).sum::<usize>()
        })
        .collect();
    for p in 0..w.packages.len() {
        let extra: Vec<Diag> = w.packages[p]
            .deps
            .iter()
            .filter(|d| counts[d.pkg] > 0)
            .map(|d| {
                Diag::new("X0151", d.line, 1, format!("dependency `{}` has {} of its own", d.name, x_syntax::many(counts[d.pkg], "error")))
                    .hint(format!("fix them first: x check {}", w.disp(&w.packages[d.pkg].root)))
            })
            .collect();
        w.packages[p].pack_diags.extend(extra);
    }
    (tables, typed)
}

/// 把命令行给的路径换成规范化的绝对路径（与诊断里的 `path` 一致）。
pub fn abs_path(p: &Path) -> PathBuf {
    World::new().abs(p)
}
