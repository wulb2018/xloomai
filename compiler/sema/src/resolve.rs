//! 名字解析（spec/modules.md 第 2–4 节）。
//!
//! 分两遍：第一遍为每个模块建立顶层名字表和方法表（`build_table`）；第二遍逐个文件解析
//! `use` 和代码里的每个名字（`resolve_file`）。两遍都只读语法树，诊断另外收集。

use std::collections::{HashMap, HashSet};

use x_syntax::ast::*;
use x_syntax::{Diag, Fix};

use crate::habits;
use crate::load::{FileId, ModId, World};
use crate::prelude;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefKind {
    Record,
    Choice,
    Distinct,
    Interface,
    Membrane,
    Strand,
    Fn,
    Act,
    Const,
}

impl DefKind {
    pub fn is_type(self) -> bool {
        matches!(self, DefKind::Record | DefKind::Choice | DefKind::Distinct | DefKind::Interface | DefKind::Membrane | DefKind::Strand)
    }

    pub fn label(self) -> &'static str {
        match self {
            DefKind::Record => "record",
            DefKind::Choice => "choice",
            DefKind::Distinct => "distinct type",
            DefKind::Interface => "interface",
            DefKind::Membrane => "membrane",
            DefKind::Strand => "strand",
            DefKind::Fn => "function",
            DefKind::Act => "act",
            DefKind::Const => "constant",
        }
    }

    /// 带冠词：`a record`、`an interface`。
    pub fn a_label(self) -> String {
        let l = self.label();
        format!("{} {l}", if l.starts_with(['a', 'i']) { "an" } else { "a" })
    }
}

/// 模块里的一个顶层声明。
#[derive(Debug, Clone, Copy)]
pub struct Def {
    pub kind: DefKind,
    pub public: bool,
    pub file: FileId,
    pub item: usize,
    pub pos: Pos,
    /// 写在测试文件里：只有本模块的测试文件能看见。
    pub test_only: bool,
}

/// 类型上的一个方法或类型上的函数。
#[derive(Debug, Clone, Copy)]
pub struct MethodDef {
    pub public: bool,
    pub type_fn: bool,
    pub file: FileId,
    pub pos: Pos,
}

#[derive(Default)]
pub struct ModTable {
    pub defs: HashMap<String, Def>,
    /// 类型名 → 方法名 → 方法。
    pub methods: HashMap<String, HashMap<String, MethodDef>>,
}

fn item_name(k: &ItemKind) -> Option<(&Ident, DefKind)> {
    Some(match k {
        ItemKind::Strand(s) => (&s.name, DefKind::Strand),
        ItemKind::Interface(i) => (&i.name, DefKind::Interface),
        ItemKind::Record(r) => (&r.name, DefKind::Record),
        ItemKind::Choice(c) => (&c.name, DefKind::Choice),
        ItemKind::Distinct(d) => (&d.name, DefKind::Distinct),
        ItemKind::Membrane(m) => (&m.name, DefKind::Membrane),
        ItemKind::Fn(f) if f.owner.is_none() => (&f.sig.name, DefKind::Fn),
        ItemKind::Act(a) => (&a.sig.name, DefKind::Act),
        ItemKind::Const(c) => (&c.name, DefKind::Const),
        _ => return None,
    })
}

fn item_of<'a>(w: &'a World, d: &Def) -> &'a ItemKind {
    &w.files[d.file].ast.as_ref().expect("a file with a name table has a syntax tree").items[d.item].kind
}

fn loc(w: &World, file: FileId, pos: Pos) -> String {
    format!("{}:{}", w.files[file].disp, pos.line)
}

fn diag(code: &'static str, pos: Pos, msg: impl Into<String>) -> Diag {
    Diag::new(code, pos.line, pos.col, msg)
}

/// 第一遍：建立一个模块的名字表和方法表。
pub fn build_table(w: &World, m: ModId, out: &mut Vec<(FileId, Diag)>) -> ModTable {
    let mut t = ModTable::default();
    let mut tests: HashMap<&str, (FileId, Pos)> = HashMap::new();
    let mut methods: Vec<(FileId, &Item, &FnDecl)> = Vec::new();
    for &f in &w.modules[m].files {
        let file = &w.files[f];
        let Some(ast) = &file.ast else { continue };
        for (idx, item) in ast.items.iter().enumerate() {
            if let ItemKind::Test(td) = &item.kind {
                if let Some(&(pf, pp)) = tests.get(td.desc.as_str()) {
                    out.push((
                        f,
                        diag("X0172", item.pos, format!("this module already has a test described as \"{}\"", td.desc))
                            .hint(format!("the first one is at {}; describe this test differently", loc(w, pf, pp))),
                    ));
                } else {
                    tests.insert(&td.desc, (f, item.pos));
                }
                continue;
            }
            if let ItemKind::Fn(fd) = &item.kind {
                if fd.owner.is_some() {
                    methods.push((f, item, fd));
                    continue;
                }
            }
            let Some((name, kind)) = item_name(&item.kind) else { continue };
            if prelude::contains(&name.name) {
                out.push((
                    f,
                    diag("X0173", name.pos, format!("`{}` is a prelude name and cannot be declared again", name.name))
                        .hint("choose another name; the prelude names are in spec/modules.md section 5"),
                ));
                continue;
            }
            if let Some(prev) = t.defs.get(&name.name) {
                out.push((
                    f,
                    diag("X0172", name.pos, format!("this module already has {1} `{0}`", name.name, prev.kind.label()))
                        .hint(format!("first defined at {}; all files of a module share one table of names", loc(w, prev.file, prev.pos))),
                ));
                continue;
            }
            t.defs.insert(
                name.name.clone(),
                Def { kind, public: item.public, file: f, item: idx, pos: name.pos, test_only: file.test },
            );
        }
    }
    for (f, item, fd) in methods {
        let (tname, type_fn) = match fd.owner.as_ref().expect("only functions with an owner type are collected") {
            FnOwner::Receiver { ty, .. } => {
                let path = &ty.terms[0].path;
                if path.len() > 1 {
                    let full: Vec<&str> = path.iter().map(|p| p.name.as_str()).collect();
                    out.push((
                        f,
                        diag("X0140", path[0].pos, format!("`{}` is a type of another module, so no method can be added to it", full.join(".")))
                            .hint("methods can only be added to types of this module; write an ordinary function instead"),
                    ));
                    continue;
                }
                (&path[0], false)
            }
            FnOwner::Type(id) => (id, true),
        };
        if !type_fn && prelude::is_type(&tname.name) && w.std_mods.get(crate::stdlib::METHODS) == Some(&m) {
            t.methods.entry(tname.name.clone()).or_default().insert(fd.sig.name.name.clone(), MethodDef { public: item.public, type_fn, file: f, pos: fd.sig.name.pos });
            continue;
        }
        let what = if type_fn { "function" } else { "method" };
        let Some(def) = t.defs.get(&tname.name).copied() else {
            if prelude::is_type(&tname.name) {
                out.push((
                    f,
                    diag("X0140", tname.pos, format!("`{}` is a prelude type, so no {what} can be added to it", tname.name))
                        .hint("methods can only be added to types of this module; write an ordinary function instead"),
                ));
            } else {
                out.push((f, diag("X0170", tname.pos, format!("this module has no type named `{}`", tname.name))));
            }
            continue;
        };
        match def.kind {
            DefKind::Record | DefKind::Choice | DefKind::Distinct => {}
            k => {
                out.push((
                    f,
                    diag("X0175", tname.pos, format!("no {what} can be added to {1} `{0}`", tname.name, k.label()))
                        .hint("methods can only be added to records, choices and distinct types"),
                ));
                continue;
            }
        }
        let mname = &fd.sig.name;
        let kind_ast = item_of(w, &def);
        if !type_fn {
            if let ItemKind::Record(r) = kind_ast {
                if r.fields.iter().any(|x| x.name.name == mname.name) {
                    out.push((
                        f,
                        diag("X0141", mname.pos, format!("record `{}` already has a field named `{}`; a method cannot have the same name as a field", tname.name, mname.name))
                            .hint("give the method another name"),
                    ));
                    continue;
                }
            }
        } else if let ItemKind::Choice(c) = kind_ast {
            if c.variants.iter().any(|v| v.name.name == mname.name) {
                out.push((
                    f,
                    diag("X0172", mname.pos, format!("choice `{}` already has a case named `{}`; a function on the type cannot have the same name as a case", tname.name, mname.name)),
                ));
                continue;
            }
        }
        let entry = t.methods.entry(tname.name.clone()).or_default();
        if let Some(prev) = entry.get(&mname.name) {
            let prev_what = if prev.type_fn { "function" } else { "method" };
            out.push((
                f,
                diag("X0172", mname.pos, format!("type `{}` already has {prev_what} `{1}`", tname.name, mname.name))
                    .hint(format!("first defined at {}", loc(w, prev.file, prev.pos))),
            ));
            continue;
        }
        entry.insert(mname.name.clone(), MethodDef { public: item.public, type_fn, file: f, pos: mname.pos });
    }
    t
}

// ---------------------------------------------------------------- 第二遍

/// `use` 的模块路径指向哪里；找不到时为 `None`（spec/modules.md 2.1）。
fn use_target(w: &World, m: ModId, segs: &[&str]) -> Option<ModId> {
    if segs[0] == "std" {
        if segs.len() != 2 {
            return None;
        }
        return w.std_mods.get(segs[1]).copied().filter(|_| segs[1] != crate::stdlib::METHODS);
    }
    let pk = &w.packages[w.modules[m].pkg?];
    let rest: Vec<String> = segs[1..].iter().map(|s| s.to_string()).collect();
    if segs[0] == pk.name {
        pk.modules.get(&rest).copied()
    } else {
        let d = pk.deps.iter().find(|d| d.name == segs[0])?;
        w.packages[d.pkg].modules.get(&rest).copied()
    }
}

/// 一个文件里每个 `use` 称呼指向的模块（不报错；名字解析已经检查过）。
pub fn file_uses(w: &World, f: FileId) -> HashMap<String, ModId> {
    let file = &w.files[f];
    let mut out = HashMap::new();
    let Some(ast) = &file.ast else { return out };
    for u in &ast.uses {
        let segs: Vec<&str> = u.path.iter().map(|p| p.name.as_str()).collect();
        let bind = u.alias.as_ref().unwrap_or_else(|| u.path.last().expect("a module path has at least one part"));
        if let Some(t) = use_target(w, file.module, &segs) {
            out.entry(bind.name.clone()).or_insert(t);
        }
    }
    out
}

struct UseB {
    target: ModId,
    pos: Pos,
    path: String,
    used: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MemberTag {
    Need,
    Give,
    Other,
}

struct Local {
    name: String,
    pos: Pos,
    /// 没用到时要报错的种类（例如"常量"）；`None` 表示没用到也不报。
    what: Option<&'static str>,
    reads: u32,
}

enum Found {
    Local,
    Member,
    Def(Def),
    Module(ModId),
    PreludeValue,
    PreludeType,
}

#[derive(Clone, Copy)]
enum TypeTarget {
    Generic,
    Def(ModId, Def),
    Prelude,
}

enum Ref {
    Value,
    Type(TypeTarget),
    Module(ModId),
    Error,
}

struct Cx<'w> {
    w: &'w World,
    src: &'w str,
    tables: &'w [Option<ModTable>],
    m: ModId,
    test: bool,
    uses: HashMap<String, UseB>,
    /// 能直接写的分支，以及它们来自哪些 `use` 的称呼（本模块和预置类型的是空的）。
    variants: HashMap<String, Vec<String>>,
    scopes: Vec<Vec<Local>>,
    labels: Vec<(&'w Ident, bool)>,
    /// 在并列模式的第二个和以后的里面：第一个里有的名字不再登记。
    or_again: bool,
    generics: Vec<String>,
    strand: Option<HashMap<String, MemberTag>>,
    /// 正在走的语句直接写在线的织入体或 `during` 体里（`during` 只能写在这些地方和线的成员里）。
    during_top: bool,
    /// 当前 `during` 的依赖路径，以及本线已经出现过的路径（X0452）。
    during_path: Vec<String>,
    during_seen: HashSet<Vec<String>>,
    diags: Vec<Diag>,
    /// 解析失败的 `use` 的称呼：之后用到它们不再重复报错。
    failed_uses: HashSet<String>,
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    // 相邻两个字符调换位置算一步（打字时最常见的错误）。
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=b.len() {
        d[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = v;
        }
    }
    d[a.len()][b.len()]
}

fn is_upper(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

/// 第二遍：解析一个文件里的 `use` 和全部名字。
pub fn resolve_file(w: &World, tables: &[Option<ModTable>], f: FileId) -> Vec<Diag> {
    let file = &w.files[f];
    let Some(ast) = &file.ast else { return Vec::new() };
    let mut cx = Cx {
        w,
        src: &file.src,
        tables,
        m: file.module,
        test: file.test,
        uses: HashMap::new(),
        variants: HashMap::new(),
        scopes: Vec::new(),
        labels: Vec::new(),
        or_again: false,
        generics: Vec::new(),
        strand: None,
        during_top: false,
        during_path: Vec::new(),
        during_seen: HashSet::new(),
        diags: Vec::new(),
        failed_uses: HashSet::new(),
    };
    cx.resolve_uses(&ast.uses);
    cx.collect_variants(ast.reweaves);
    for item in &ast.items {
        cx.item(item);
    }
    let mut unused: Vec<(&String, &UseB)> = cx.uses.iter().filter(|(_, u)| !u.used).collect();
    unused.sort_by_key(|(_, u)| (u.pos.line, u.pos.col));
    let unused: Vec<Diag> = unused
        .into_iter()
        .map(|(name, u)| {
            diag("X0162", u.pos, format!("module `{}` is imported as `{name}` but never used", u.path)).hint("delete this `use` line")
        })
        .collect();
    cx.diags.extend(unused);
    cx.diags
}

impl<'w> Cx<'w> {
    fn report(&mut self, d: Diag) {
        self.diags.push(d);
    }

    fn table(&self, m: ModId) -> Option<&'w ModTable> {
        self.tables[m].as_ref()
    }

    fn own_def(&self, name: &str) -> Option<Def> {
        self.table(self.m)?.defs.get(name).filter(|d| !d.test_only || self.test).copied()
    }

    // ------------------------------------------------------------ use

    fn resolve_uses(&mut self, uses: &'w [Use]) {
        for u in uses {
            let segs: Vec<&str> = u.path.iter().map(|p| p.name.as_str()).collect();
            let full = segs.join(".");
            let bind = u.alias.as_ref().unwrap_or_else(|| u.path.last().expect("a module path has at least one part"));
            let Some(target) = use_target(self.w, self.m, &segs) else {
                self.failed_uses.insert(bind.name.clone());
                let hint = self.use_hint(segs[0]);
                self.report(diag("X0160", u.path[0].pos, format!("there is no module `{full}`")).hint(hint));
                continue;
            };
            if segs == ["std", "testing"] && !self.test {
                self.report(
                    diag("X0473", u.path[0].pos, "`std.testing` can only be used in test files")
                        .hint("the name of a test file ends in `_test.x` (testing.md section 4)"),
                );
                continue;
            }
            if target == self.m {
                self.report(
                    diag("X0163", u.path[0].pos, format!("`{full}` is the module of this file"))
                        .hint("declarations of the same module (the same directory) can be used directly; delete this `use` line"),
                );
                continue;
            }
            if let Some(prev) = self.uses.get(&bind.name) {
                let msg = format!("the name `{}` is already taken by `use {2}` on line {1}", bind.name, prev.pos.line, prev.path);
                self.report(diag("X0161", bind.pos, msg).hint("give one of them another name with `as`"));
                continue;
            }
            if let Some(d) = self.own_def(&bind.name) {
                let msg = format!("the name `{}` is also the name of {} `{}` in this module", bind.name, d.kind.label(), bind.name);
                self.report(diag("X0161", bind.pos, msg).hint("give the module another name with `as`"));
                continue;
            }
            self.uses.insert(bind.name.clone(), UseB { target, pos: u.pos, path: full, used: false });
        }
    }

    fn use_hint(&self, first: &str) -> String {
        let w = self.w;
        match w.modules[self.m].pkg {
            None => {
                if first == "std" {
                    format!("the standard library has: {}", prelude::STD_MODULES.iter().map(|s| format!("std.{s}")).collect::<Vec<_>>().join(", "))
                } else {
                    "this file is not in a package (there is no x.pack in any directory above it), so it can only use the standard library; to use other modules, create a package first (spec/modules.md 1.1)".into()
                }
            }
            Some(p) => {
                let pk = &w.packages[p];
                let mut mods: Vec<String> = pk
                    .modules
                    .keys()
                    .map(|k| if k.is_empty() { pk.name.clone() } else { format!("{}.{}", pk.name, k.join(".")) })
                    .collect();
                mods.sort();
                let deps: Vec<&str> = pk.deps.iter().map(|d| d.name.as_str()).collect();
                let mut s = format!("the modules of this package are: {}", mods.join(", "));
                if !deps.is_empty() {
                    s.push_str(&format!("; the packages it depends on: {}", deps.join(", ")));
                }
                s.push_str("; the standard library starts with std. To use another package, first add a depend line to x.pack");
                s
            }
        }
    }

    /// 匹配里单独一个名字是不是分支：在本模块、引入的模块、预置类型的分支里找。
    /// 准确的判断要靠被匹配值的类型，等类型检查（M2 后半部分）实现后替换。
    fn collect_variants(&mut self, reweaves: bool) {
        let w = self.w;
        let mut all: HashMap<String, Vec<String>> = prelude::VARIANTS.iter().map(|s| (s.to_string(), Vec::new())).collect();
        let mut add = |t: &ModTable, alias: Option<&String>, test: bool| {
            for d in t.defs.values() {
                if d.kind == DefKind::Choice && (alias.is_none() || d.public) && (!d.test_only || test) {
                    if let ItemKind::Choice(c) = item_of(w, d) {
                        for v in &c.variants {
                            all.entry(v.name.name.clone()).or_default().extend(alias.cloned());
                        }
                    }
                }
            }
        };
        if let Some(t) = self.table(self.m) {
            add(t, None, self.test);
        }
        for (alias, u) in &self.uses {
            if let Some(t) = self.tables[u.target].as_ref() {
                add(t, Some(alias), false);
            }
        }
        // `reweave` 的结果是 `Result[Unit, upgrade.Refused]`，不写出类型名就不用 `use`（types.md 8.6）。
        if let Some(t) = w.std_mods.get("upgrade").filter(|_| reweaves).and_then(|m| self.tables[*m].as_ref()) {
            add(t, Some(&String::new()), false);
        }
        // 提交草稿的结果是 `Result[Unit, testing.ApproveErr]`（testing.md 3.3），也一样。
        if let Some(t) = w.std_mods.get("testing").filter(|_| self.test).and_then(|m| self.tables[*m].as_ref()) {
            add(t, Some(&String::new()), false);
        }
        self.variants = all;
    }

    // ------------------------------------------------------------ 作用域

    fn push(&mut self) {
        self.scopes.push(Vec::new());
    }

    fn pop(&mut self) {
        let Some(scope) = self.scopes.pop() else { return };
        for l in scope {
            if l.reads == 0 {
                if let Some(what) = l.what {
                    let hint = match what {
                        "match binding" => "if you do not need the value, write `_`",
                        "else binding" => "if you do not need the error, remove the `|...|`",
                        _ => "delete it; to only run the expression on the right, write the expression on its own line",
                    };
                    // `"{n}"` 忘了反斜杠：字符串里写着这个名字，却没有用到它。
                    let hint = match self.src.contains(&format!("{{{}}}", l.name)) {
                        true => format!("a value in a string needs a backslash: `\\{{{}}}`; if you really do not need it, delete it", l.name),
                        false => hint.to_string(),
                    };
                    self.report(diag("X0174", l.pos, format!("{what} `{}` is never used", l.name)).hint(hint));
                }
            }
        }
    }

    /// 在一个新的函数（或织入体、测试体）里运行：外面的局部名字一律看不见。
    fn in_body(&mut self, f: impl FnOnce(&mut Self)) {
        let saved = std::mem::take(&mut self.scopes);
        self.push();
        f(self);
        self.pop();
        self.scopes = saved;
    }

    fn shadowed(&self, name: &str) -> Option<String> {
        for scope in self.scopes.iter().rev() {
            if let Some(l) = scope.iter().rev().find(|l| l.name == name) {
                return Some(format!("the local name `{name}` on line {}", l.pos.line));
            }
        }
        if self.strand.as_ref().is_some_and(|s| s.contains_key(name)) {
            return Some(format!("member `{name}` of the strand"));
        }
        if let Some(d) = self.own_def(name) {
            return Some(format!("{} `{name}` of this module ({})", d.kind.label(), loc(self.w, d.file, d.pos)));
        }
        if self.uses.contains_key(name) {
            return Some(format!("the module name `{name}` from use"));
        }
        if prelude::is_value(name) {
            return Some(format!("the prelude name `{name}`"));
        }
        None
    }

    fn bind(&mut self, id: &Ident, what: Option<&'static str>) {
        if self.or_again && self.scopes.last().is_some_and(|s| s.iter().any(|l| l.name == id.name)) {
            return;
        }
        if let Some(src) = self.shadowed(&id.name) {
            self.report(
                diag("X0173", id.pos, format!("the new name `{}` is the same as {src}", id.name))
                    .hint("choose another name; in X a new name cannot hide one that is already visible"),
            );
        }
        let l = Local { name: id.name.clone(), pos: id.pos, what, reads: 0 };
        match self.scopes.last_mut() {
            Some(s) => s.push(l),
            None => self.scopes.push(vec![l]),
        }
    }

    fn bind_params(&mut self, params: &[Param]) {
        let mut seen: HashSet<&str> = HashSet::new();
        for p in params {
            if !seen.insert(&p.name.name) {
                self.report(diag("X0172", p.name.pos, format!("duplicate parameter `{}`", p.name.name)));
                continue;
            }
            self.bind(&p.name, None);
        }
    }

    fn push_generics(&mut self, gs: &[GenParam]) -> usize {
        let mark = self.generics.len();
        let mut seen: HashSet<&str> = HashSet::new();
        for g in gs {
            if !seen.insert(&g.name.name) {
                self.report(diag("X0172", g.name.pos, format!("duplicate type parameter `{}`", g.name.name)));
            }
            // `fn (s: Stack[T]) has[T: Eq](...)`：给接收者的 `T` 加上要求，不是新的参数。
            if !self.generics.contains(&g.name.name) {
                self.generics.push(g.name.name.clone());
            }
        }
        mark
    }

    // ------------------------------------------------------------ 查找

    fn lookup(&mut self, name: &str, read: bool) -> Option<Found> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(l) = scope.iter_mut().rev().find(|l| l.name == name) {
                if read {
                    l.reads += 1;
                }
                return Some(Found::Local);
            }
        }
        if self.strand.as_ref().is_some_and(|s| s.contains_key(name)) {
            return Some(Found::Member);
        }
        if let Some(d) = self.own_def(name) {
            return Some(Found::Def(d));
        }
        if let Some(u) = self.uses.get_mut(name) {
            u.used = true;
            return Some(Found::Module(u.target));
        }
        if prelude::is_value(name) {
            return Some(Found::PreludeValue);
        }
        if prelude::is_type(name) {
            return Some(Found::PreludeType);
        }
        None
    }

    /// 本模块哪个选择有叫 `name` 的分支：`red` 要写成 `Color.red`。
    fn variant_of(&self, name: &str) -> Option<habits::Habit> {
        let t = self.table(self.m)?;
        let mut found = t.defs.iter().filter(|(_, d)| match item_of(self.w, d) {
            ItemKind::Choice(c) => c.variants.iter().any(|v| v.name.name == name),
            _ => false,
        });
        let (choice, _) = found.next()?;
        let to = format!("{choice}.{name}");
        let hint = format!("a case of a choice needs its type: `{to}`; only `match` can use `{name}` alone");
        // 几个选择都有这个分支时，不知道是哪一个。
        Some(habits::Habit { hint, replace: found.next().is_none().then_some(to) })
    }

    fn undefined(&mut self, name: &str, pos: Pos, what: &str) {
        if self.failed_uses.contains(name) {
            return;
        }
        // 程序自己的名字先猜；都不像时，再看是不是别的语言的名字，最后才猜预置的。
        let mut cands: Vec<String> = Vec::new();
        for s in &self.scopes {
            cands.extend(s.iter().map(|l| l.name.clone()));
        }
        if let Some(s) = &self.strand {
            cands.extend(s.keys().cloned());
        }
        if let Some(t) = self.table(self.m) {
            cands.extend(t.defs.iter().filter(|(_, d)| !d.test_only || self.test).map(|(n, _)| n.clone()));
        }
        cands.extend(self.uses.keys().cloned());
        cands.extend(self.generics.iter().cloned());
        let own = suggest(name, &cands);
        // 想写的多半是它：别再说它没有用到、可以删掉。
        if let Some(l) = own.as_ref().and_then(|o| self.scopes.iter_mut().rev().flat_map(|s| s.iter_mut().rev()).find(|l| l.name == *o)) {
            l.reads += 1;
        }
        let habit = match what {
            "type" => x_syntax::habits::type_name(name).map(|(hint, to)| habits::Habit { hint, replace: to.map(str::to_string) }),
            "name" => self.variant_of(name).or_else(|| habits::name(name)),
            _ => None,
        };
        cands.extend(prelude::VALUES.iter().chain(prelude::TYPES).map(|s| s.to_string()));
        let fix = |to: String| Fix { line: pos.line, col: pos.col, len: name.chars().count() as u32, replace: to };
        let mut d = diag("X0170", pos, format!("unknown {what} `{name}`"));
        if let Some(b) = habit {
            // 两种都说得通时都写上，不给改法。
            d = match (own, b.replace) {
                (Some(o), _) => d.hint(format!("did you mean `{o}`? It could also be: {}", b.hint)),
                (None, Some(to)) => d.hint(b.hint).fix(fix(to)),
                (None, None) => d.hint(b.hint),
            };
        } else if let Some(h) = suggest(name, &cands) {
            d = d.hint(format!("did you mean `{h}`?")).fix(fix(h));
        } else if prelude::STD_MODULES.contains(&name) {
            d = d.hint(format!("write `use std.{name}` at the top of the file first"));
        } else if let Some(m) = self.module_named(name) {
            d = d.hint(format!("write `use {m}` at the top of the file first"));
        }
        self.report(d);
    }

    /// `reweave` 里 `replace` 后面的名字：本线某个 `need` 的键，指提供它的那根线（grammar.md 6.4）。
    fn reweave_target(&mut self, t: &Ident) {
        match self.strand.as_ref().map(|s| s.get(&t.name).copied()) {
            Some(Some(MemberTag::Need)) => {}
            Some(_) => self.report(
                diag("X0170", t.pos, format!("this strand has no dependency named `{}`", t.name)).hint("write the key of a `need` of this strand, for the strand that provides it; to replace the strand itself write `replace self with path`"),
            ),
            None => self.report(diag("X0170", t.pos, "`reweave` can only be used in a strand")),
        }
    }

    /// 本包里最后一段叫 `name` 的模块，用于提示"要先 use"。
    fn module_named(&self, name: &str) -> Option<String> {
        let w = self.w;
        let pk = &w.packages[w.modules[self.m].pkg?];
        let mut hits: Vec<String> = pk
            .modules
            .keys()
            .filter(|k| k.last().is_some_and(|l| l == name))
            .map(|k| format!("{}.{}", pk.name, k.join(".")))
            .collect();
        for d in &pk.deps {
            if d.name == name {
                hits.push(d.name.clone());
            }
        }
        hits.sort();
        hits.into_iter().next()
    }

    /// 在别的模块 `m` 里找一个名字：要写了 `pub`，并且不在测试文件里。线不写 `pub`，测试文件里可以直接用（`weave 模块.线`）。
    fn foreign_def(&mut self, m: ModId, id: &Ident, modname: &str) -> Option<Def> {
        let Some(t) = self.table(m) else { return None };
        match t.defs.get(&id.name) {
            Some(d) if !d.test_only => {
                if d.kind == DefKind::Strand {
                    if self.test {
                        return Some(*d);
                    }
                    self.report(
                        diag("X0171", id.pos, format!("strand `{}` of module `{modname}` cannot be used directly", id.name))
                            .hint("strands use each other through `need` and `give`; only a test file can write `weave module.Strand`"),
                    );
                    return None;
                }
                if !d.public {
                    let at = loc(self.w, d.file, d.pos);
                    self.report(
                        diag("X0171", id.pos, format!("{} `{}` of module `{modname}` is not `pub`, so other modules cannot use it", d.kind.label(), id.name))
                            .hint(format!("add `pub` in front of the declaration at {at}")),
                    );
                    return None;
                }
                Some(*d)
            }
            _ => {
                let mut d = diag("X0170", id.pos, format!("module `{modname}` has nothing named `{}`", id.name));
                let shown = |d: &Def| (d.public || d.kind == DefKind::Strand && self.test) && !d.test_only;
                let cands: Vec<String> = t.defs.iter().filter(|(_, d)| shown(d)).map(|(n, _)| n.clone()).collect();
                if let Some(h) = suggest(&id.name, &cands) {
                    d = d.hint(format!("did you mean `{h}`?")).fix(Fix {
                        line: id.pos.line,
                        col: id.pos.col,
                        len: id.name.chars().count() as u32,
                        replace: h,
                    });
                }
                if let Some(b) = habits::in_module(modname, &id.name) {
                    let len = id.name.chars().count() as u32;
                    d = Diag { hint: Some(b.hint), fix: b.replace.map(|replace| Fix { line: id.pos.line, col: id.pos.col, len, replace }), ..d };
                }
                self.report(d);
                None
            }
        }
    }

    // ------------------------------------------------------------ 类型

    fn type_path(&mut self, path: &[Ident]) -> Option<TypeTarget> {
        let first = &path[0];
        if path.len() > 2 {
            self.report(
                diag("X0170", path[1].pos, format!("`{}` cannot be written here", path.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(".")))
                    .hint("write a type of a module as `module.Type`; a submodule needs a use of its own"),
            );
            return None;
        }
        if path.len() == 2 {
            let last = &path[1];
            match self.lookup(&first.name, true) {
                Some(Found::Module(m)) => {
                    let modname = self.w.modules[m].name.clone();
                    let d = self.foreign_def(m, last, &modname)?;
                    if !d.kind.is_type() {
                        self.report(diag("X0175", last.pos, format!("expected a type, found {2} `{0}.{1}`", first.name, last.name, d.kind.label())));
                        return None;
                    }
                    return Some(TypeTarget::Def(m, d));
                }
                Some(Found::Def(d)) if d.kind.is_type() => {
                    self.report(diag("X0170", last.pos, format!("{} `{}` cannot contain a type `{}`", d.kind.label(), first.name, last.name)));
                    return None;
                }
                Some(_) => {
                    self.report(diag("X0175", first.pos, format!("`{}` is not a module imported with use", first.name)));
                    return None;
                }
                None => {
                    self.undefined(&first.name, first.pos, "module");
                    return None;
                }
            }
        }
        if self.generics.iter().any(|g| *g == first.name) {
            return Some(TypeTarget::Generic);
        }
        match self.lookup(&first.name, true) {
            Some(Found::Def(d)) if d.kind.is_type() => Some(TypeTarget::Def(self.m, d)),
            Some(Found::Def(d)) => {
                self.report(diag("X0175", first.pos, format!("expected a type, found {1} `{0}`", first.name, d.kind.label())));
                None
            }
            Some(Found::PreludeType) => Some(TypeTarget::Prelude),
            Some(Found::Module(_)) => {
                self.report(
                    diag("X0175", first.pos, format!("expected a type, found module `{}`", first.name)).hint(format!("write `{}.Type`", first.name)),
                );
                None
            }
            Some(_) => {
                self.report(diag("X0175", first.pos, format!("expected a type, found the value `{}`", first.name)));
                None
            }
            None => {
                self.undefined(&first.name, first.pos, "type");
                None
            }
        }
    }

    fn ty(&mut self, t: &Type) {
        for term in &t.terms {
            self.type_path(&term.path);
            for a in &term.args {
                self.ty(a);
            }
        }
    }

    fn iface_ref(&mut self, r: &IfaceRef) {
        let Some(target) = self.type_path(&r.path) else { return };
        let shown = r.path.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(".");
        let pos = r.path[0].pos;
        match target {
            TypeTarget::Def(_, d) => {
                let declared = match item_of(self.w, &d) {
                    ItemKind::Interface(i) => i.version,
                    ItemKind::Membrane(m) => m.version,
                    _ => {
                        self.report(
                            diag("X0175", pos, format!("expected an interface or a membrane after `need` / `give`, found {} `{shown}`", d.kind.label())),
                        );
                        return;
                    }
                };
                if declared != r.major {
                    self.report(
                        diag("X0176", pos, format!("`{shown}` is declared as version {declared}, but version {} is written here", r.major))
                            .hint(format!("write `{shown}@{declared}`")),
                    );
                }
            }
            _ => self.report(diag("X0175", pos, format!("`{shown}` is not an interface or a membrane, so it cannot follow `need` / `give`"))),
        }
    }

    // ------------------------------------------------------------ 声明

    fn item(&mut self, item: &'w Item) {
        match &item.kind {
            ItemKind::Record(r) => {
                let mark = self.push_generics(&r.generics);
                let mut seen: HashSet<&str> = HashSet::new();
                for fd in &r.fields {
                    if !seen.insert(&fd.name.name) {
                        self.report(diag("X0172", fd.name.pos, format!("record `{}` has a duplicate field `{}`", r.name.name, fd.name.name)));
                    }
                    self.ty(&fd.ty);
                    if let Some(value) = &fd.default {
                        self.in_body(|cx| cx.expr(value));
                    }
                }
                self.generics.truncate(mark);
            }
            ItemKind::Choice(c) => {
                let mark = self.push_generics(&c.generics);
                let mut seen: HashSet<&str> = HashSet::new();
                for v in &c.variants {
                    if !seen.insert(&v.name.name) {
                        self.report(diag("X0172", v.name.pos, format!("choice `{}` has a duplicate case `{}`", c.name.name, v.name.name)));
                    }
                    if let Some(fields) = &v.fields {
                        let mut fs: HashSet<&str> = HashSet::new();
                        for p in fields {
                            if !fs.insert(&p.name.name) {
                                self.report(diag("X0172", p.name.pos, format!("case `{}` has a duplicate field `{}`", v.name.name, p.name.name)));
                            }
                            self.ty(&p.ty);
                        }
                    }
                }
                self.generics.truncate(mark);
            }
            ItemKind::Distinct(d) => self.ty(&d.ty),
            ItemKind::Interface(i) => {
                let mut seen: HashSet<&str> = HashSet::new();
                for mem in &i.members {
                    let (name, generics, params, ret) = match &mem.sig {
                        Sig::Fn(s) => (&s.name, &s.generics, &s.params, &s.ret),
                        Sig::Act(s) => (&s.name, &s.generics, &s.params, &s.ret),
                    };
                    if !seen.insert(&name.name) {
                        self.report(diag("X0172", name.pos, format!("interface `{}` has a duplicate member `{}`", i.name.name, name.name)));
                    }
                    let mark = self.push_generics(generics);
                    let mut ps: HashSet<&str> = HashSet::new();
                    for p in params {
                        if !ps.insert(&p.name.name) {
                            self.report(diag("X0172", p.name.pos, format!("duplicate parameter `{}`", p.name.name)));
                        }
                        self.ty(&p.ty);
                    }
                    if let Some(r) = ret {
                        self.ty(r);
                    }
                    self.generics.truncate(mark);
                }
            }
            ItemKind::Membrane(mb) => {
                let mut seen: HashSet<&str> = HashSet::new();
                for fd in &mb.fields {
                    if !seen.insert(&fd.name.name) {
                        self.report(diag("X0172", fd.name.pos, format!("membrane `{}` has a duplicate field `{}`", mb.name.name, fd.name.name)));
                    }
                    self.ty(&fd.ty);
                }
            }
            ItemKind::Strand(s) => self.strand(s),
            ItemKind::Fn(fd) => self.fn_decl(fd),
            ItemKind::Act(a) => self.act(a),
            ItemKind::Const(c) => {
                if let Some(t) = &c.ty {
                    self.ty(t);
                }
                self.in_body(|cx| cx.expr(&c.value));
            }
            ItemKind::Test(t) => self.in_body(|cx| cx.block(&t.body)),
        }
    }

    fn fn_decl(&mut self, fd: &'w FnDecl) {
        let mark = self.generics.len();
        // 泛型类型的方法沿用类型的参数：`fn (s: Stack[T]) top()` 里的 `T`。
        if let Some(FnOwner::Receiver { ty, .. }) = &fd.owner {
            for a in &ty.terms[0].args {
                if let [term] = a.terms.as_slice() {
                    if term.path.len() == 1 && term.args.is_empty() && !self.generics.contains(&term.path[0].name) {
                        self.generics.push(term.path[0].name.clone());
                    }
                }
            }
        }
        self.push_generics(&fd.sig.generics);
        if let Some(FnOwner::Receiver { ty, .. }) = &fd.owner {
            let path = &ty.terms[0].path;
            if path.len() > 1 {
                // 第一遍已经报了 X0140；这里只把用到的模块称呼记为已用。
                if let Some(u) = self.uses.get_mut(&path[0].name) {
                    u.used = true;
                }
            }
        }
        for p in &fd.sig.params {
            self.ty(&p.ty);
        }
        if let Some(r) = &fd.sig.ret {
            self.ty(r);
        }
        self.in_body(|cx| {
            if let Some(FnOwner::Receiver { name, .. }) = &fd.owner {
                if fd.sig.params.iter().any(|p| p.name.name == name.name) {
                    cx.report(diag("X0172", name.pos, format!("receiver `{}` has the same name as a parameter", name.name)));
                }
                cx.bind(name, None);
            }
            cx.bind_params(&fd.sig.params);
            cx.block(&fd.body);
        });
        self.generics.truncate(mark);
    }

    fn act(&mut self, a: &'w ActDecl) {
        let mark = self.push_generics(&a.sig.generics);
        for p in &a.sig.params {
            self.ty(&p.ty);
        }
        if let Some(r) = &a.sig.ret {
            self.ty(r);
        }
        self.in_body(|cx| {
            cx.bind_params(&a.sig.params);
            cx.block(&a.forward);
            cx.push();
            if let Some(b) = &a.backward_arg {
                cx.bind(b, None);
            }
            cx.block(&a.backward);
            cx.pop();
        });
        self.generics.truncate(mark);
    }

    fn strand(&mut self, s: &'w Strand) {
        let mut members: HashMap<String, MemberTag> = HashMap::new();
        for mem in &s.members {
            let (id, tag) = match &mem.kind {
                MemberKind::Need(n) => (&n.key, MemberTag::Need),
                MemberKind::Give(g) => (&g.key, MemberTag::Give),
                MemberKind::Keep(k) => (&k.name, MemberTag::Other),
                MemberKind::Var(v) => (&v.name, MemberTag::Other),
                MemberKind::Const(c) => (&c.name, MemberTag::Other),
                MemberKind::Fn(f) => (&f.sig.name, MemberTag::Other),
                MemberKind::Act(a) => (&a.sig.name, MemberTag::Other),
                MemberKind::Tool(t) => (&t.name, MemberTag::Other),
                MemberKind::Weave(_) | MemberKind::During(_) | MemberKind::Migrate(_) => continue,
            };
            if members.contains_key(&id.name) {
                self.report(diag("X0172", id.pos, format!("strand `{}` already has a member named `{}`", s.name.name, id.name)));
                continue;
            }
            members.insert(id.name.clone(), tag);
        }
        self.strand = Some(members);
        self.during_seen.clear();
        for mem in &s.members {
            match &mem.kind {
                MemberKind::Need(n) => self.iface_ref(&n.iface),
                MemberKind::Give(g) => self.iface_ref(&g.iface),
                MemberKind::Keep(k) => {
                    self.ty(&k.ty);
                    self.in_body(|cx| cx.expr(&k.init));
                }
                MemberKind::Var(v) => {
                    self.ty(&v.ty);
                    self.in_body(|cx| cx.expr(&v.init));
                }
                MemberKind::Const(c) => {
                    if let Some(t) = &c.ty {
                        self.ty(t);
                    }
                    self.in_body(|cx| cx.expr(&c.value));
                }
                MemberKind::Weave(b) => self.in_body(|cx| cx.top_block(b)),
                MemberKind::During(d) => self.in_body(|cx| cx.during(d, true)),
                MemberKind::Fn(f) => self.fn_decl(f),
                MemberKind::Act(a) => self.act(a),
                MemberKind::Tool(t) => {
                    for p in &t.params {
                        self.ty(&p.ty);
                    }
                    if let Some(r) = &t.ret {
                        self.ty(r);
                    }
                    self.in_body(|cx| {
                        cx.bind_params(&t.params);
                        cx.block(&t.body);
                    });
                }
                MemberKind::Migrate(mg) => {
                    self.ty(&mg.from);
                    self.in_body(|cx| {
                        cx.bind(&mg.binding, None);
                        cx.block(&mg.body);
                    });
                }
            }
        }
        self.strand = None;
    }

    /// `placed`：写在了允许的位置。写错位置的只解析名字，不参与路径的检查。
    fn during(&mut self, d: &'w During, placed: bool) {
        match self.strand.as_ref().map(|s| s.get(&d.dep.name).copied()) {
            Some(Some(MemberTag::Need)) => {}
            Some(_) => self.report(
                diag("X0170", d.dep.pos, format!("this strand has no dependency named `{}`", d.dep.name)).hint("`during` must be followed by the name of a `need` of this strand"),
            ),
            None => self.report(diag("X0170", d.dep.pos, format!("`during {}` can only be used in a strand", d.dep.name))),
        }
        self.during_path.push(d.dep.name.clone());
        if self.strand.is_some() && placed {
            let path = self.during_path.clone();
            if path[..path.len() - 1].contains(&d.dep.name) {
                self.report(
                    diag("X0452", d.dep.pos, format!("`during {}` is inside another `during` for the same key", d.dep.name))
                        .hint("the outer `during` already makes sure that the dependency is there; write the code directly in it"),
                );
            } else if !self.during_seen.insert(path.clone()) {
                self.report(
                    diag("X0452", d.dep.pos, format!("the dependency path `{}` has two `during` blocks", path.join(" ")))
                        .hint("merge them into one `during` block"),
                );
            }
        }
        self.top_block(&d.body);
        self.during_path.pop();
    }

    /// 织入体、`during` 体：直接写在里面的语句可以是 `during`。
    fn top_block(&mut self, b: &'w Block) {
        self.push();
        for s in &b.stmts {
            self.during_top = true;
            self.stmt(s);
        }
        self.during_top = false;
        self.pop();
    }

    // ------------------------------------------------------------ 语句

    fn block(&mut self, b: &'w Block) {
        let top = std::mem::replace(&mut self.during_top, false);
        self.push();
        for s in &b.stmts {
            self.during_top = false;
            self.stmt(s);
        }
        self.pop();
        self.during_top = top;
    }

    fn cond(&mut self, c: &'w Cond) {
        self.expr(c.value());
        if let Cond::Bind { name, .. } = c {
            self.bind(name, Some("constant"));
        }
    }

    fn separate_labels(&mut self, f: impl FnOnce(&mut Self)) {
        let saved = std::mem::take(&mut self.labels);
        f(self);
        self.labels = saved;
    }

    fn loop_body(&mut self, label: &'w Option<Ident>, body: &'w Block) {
        let Some(id) = label else { return self.block(body) };
        let duplicate = self.labels.iter().any(|(n, _)| n.name == id.name);
        if duplicate {
            self.report(diag("X0172", id.pos, format!("a surrounding loop already has the label `{}`", id.name)));
        }
        self.labels.push((id, duplicate));
        self.block(body);
        if let Some((_, false)) = self.labels.pop() {
            self.report(diag("X0174", id.pos, format!("loop label `{}` is never used", id.name))
                .hint(format!("delete it, or write `break {}`", id.name)));
        }
    }

    fn stmt(&mut self, s: &'w Stmt) {
        match &s.kind {
            StmtKind::Unpack { pat, value } => {
                self.expr(value);
                self.pattern(pat);
            }
            StmtKind::Const(c) => {
                if let Some(t) = &c.ty {
                    self.ty(t);
                }
                self.expr(&c.value);
                if let Some(e) = &c.else_ {
                    self.push();
                    if let Some(b) = &e.binding {
                        self.bind(b, Some("else binding"));
                    }
                    self.block(&e.body);
                    self.pop();
                }
                self.bind(&c.name, Some("constant"));
            }
            StmtKind::Var { name, ty, value } => {
                if let Some(t) = ty {
                    self.ty(t);
                }
                self.expr(value);
                self.bind(name, Some("variable"));
            }
            StmtKind::Set { place, value } | StmtKind::RevAssign { place, value } => {
                self.expr(value);
                self.place(place);
            }
            StmtKind::If { arms, else_ } => {
                for (c, b) in arms {
                    self.push();
                    self.cond(c);
                    self.block(b);
                    self.pop();
                }
                if let Some(b) = else_ {
                    self.block(b);
                }
            }
            StmtKind::For(f) => {
                self.expr(&f.iter);
                if let Some(step) = &f.step {
                    self.expr(step);
                }
                self.push();
                for name in f.names() {
                    self.bind(name, None);
                }
                self.loop_body(&f.label, &f.body);
                self.pop();
            }
            StmtKind::While { label, cond, body } => {
                self.push();
                self.cond(cond);
                self.loop_body(label, body);
                self.pop();
            }
            StmtKind::Trial { body, otherwise } => {
                self.block(body);
                if let Some(b) = otherwise {
                    self.block(b);
                }
            }
            StmtKind::Hold(b) => {
                if self.strand.is_none() {
                    self.report(
                        diag("X0029", s.pos, "`hold` can only be used in a strand")
                            .hint("`hold` keeps other calls out of this strand while it waits; top-level functions and tests do not belong to a strand, so there is nothing to hold"),
                    );
                }
                self.block(b);
            }
            StmtKind::During(d) => {
                let placed = self.strand.is_none() || self.during_top;
                if !placed {
                    self.report(
                        diag("X0452", d.dep.pos, format!("misplaced `during {}`", d.dep.name))
                            .hint("`during` is a member of a strand, or stands directly in a weave block or another `during`; it cannot be inside an if, a loop, a function or anything else"),
                    );
                }
                let top = std::mem::replace(&mut self.during_top, false);
                let saved = if top { Vec::new() } else { std::mem::take(&mut self.during_path) };
                self.separate_labels(|cx| cx.during(d, placed));
                if !top {
                    self.during_path = saved;
                }
                self.during_top = top;
            }
            StmtKind::Return(e) => {
                if let Some(e) = e {
                    self.expr(e);
                }
            }
            StmtKind::Break(label) | StmtKind::Continue(label) => {
                if let Some(id) = label {
                    if let Some((_, used)) = self.labels.iter_mut().rev().find(|(n, _)| n.name == id.name) {
                        *used = true;
                    } else {
                        let mut d = diag("X0342", id.pos, format!("there is no loop labelled `{}` around this", id.name));
                        let names: Vec<_> = self.labels.iter().map(|(n, _)| n.name.clone()).collect();
                        if let Some(name) = suggest(&id.name, &names) {
                            d = d.hint(format!("did you mean `{name}`?"));
                        }
                        self.report(d);
                    }
                }
            }
            StmtKind::Require(e) | StmtKind::Expect(e) | StmtKind::Wait(e) => self.expr(e),
            StmtKind::Provide { key, value } => {
                match self.strand.as_ref().map(|s| s.get(&key.name).copied()) {
                    Some(Some(MemberTag::Give)) => {}
                    Some(_) => self.report(
                        diag("X0170", key.pos, format!("this strand has no give named `{}`", key.name)).hint("`provide` must be followed by the name of a `give` of this strand"),
                    ),
                    None => self.report(diag("X0170", key.pos, format!("`provide {}` can only be used in a strand", key.name))),
                }
                self.expr(value);
            }
            StmtKind::Fire { action, compensate, bind, .. } => {
                self.fire(action, compensate.as_ref());
                if let Some(b) = bind {
                    self.bind(b, Some("constant"));
                }
            }
            StmtKind::Draft(b) => self.separate_labels(|cx| cx.block(b)),
            StmtKind::Apply { binding, body } => {
                self.push();
                self.bind(binding, None);
                self.separate_labels(|cx| cx.block(body));
                self.pop();
            }
            StmtKind::Expr { expr, undo } => {
                self.expr(expr);
                if let Some(u) = undo {
                    self.expr(u);
                }
            }
        }
    }

    /// `set` / `<~` 的左边：单独一个局部名字是写，不算"用到"。
    fn place(&mut self, e: &'w Expr) {
        if let ExprKind::Name(n) = &e.kind {
            match self.lookup(n, false) {
                Some(Found::Local | Found::Member) => {}
                Some(_) => self.report(diag("X0175", e.pos, format!("`{n}` is not a variable, so it cannot be assigned"))),
                None => self.undefined(n, e.pos, "variable"),
            }
        } else {
            self.expr(e);
        }
    }

    // ------------------------------------------------------------ 表达式

    /// 名字和 `a.b.c` 链：可能是值、类型或模块。
    fn path_ref(&mut self, e: &'w Expr) -> Ref {
        match &e.kind {
            ExprKind::Name(n) => match self.lookup(n, true) {
                Some(Found::Local | Found::Member | Found::PreludeValue) => Ref::Value,
                Some(Found::Def(d)) if d.kind.is_type() => Ref::Type(TypeTarget::Def(self.m, d)),
                Some(Found::Def(_)) => Ref::Value,
                Some(Found::Module(t)) => Ref::Module(t),
                Some(Found::PreludeType) => Ref::Type(TypeTarget::Prelude),
                None => {
                    if self.generics.iter().any(|g| g == n) {
                        return Ref::Type(TypeTarget::Generic);
                    }
                    self.undefined(n, e.pos, "name");
                    Ref::Error
                }
            },
            ExprKind::Field { base, name } => match self.path_ref(base) {
                Ref::Module(m) => {
                    let modname = self.w.modules[m].name.clone();
                    match self.foreign_def(m, name, &modname) {
                        Some(d) if d.kind.is_type() => Ref::Type(TypeTarget::Def(m, d)),
                        Some(_) => Ref::Value,
                        None => Ref::Error,
                    }
                }
                Ref::Type(TypeTarget::Def(m, d)) => self.type_member(m, d, name),
                Ref::Type(_) | Ref::Value => Ref::Value,
                Ref::Error => Ref::Error,
            },
            _ => {
                self.expr(e);
                Ref::Value
            }
        }
    }

    /// `类型.名字`：选择的分支，或者类型上的函数（spec/modules.md 4.3）。
    fn type_member(&mut self, m: ModId, d: Def, name: &Ident) -> Ref {
        let w = self.w;
        let tname = match item_name(item_of(w, &d)) {
            Some((id, _)) => id.name.clone(),
            None => return Ref::Value,
        };
        if let ItemKind::Choice(c) = item_of(w, &d) {
            if c.variants.iter().any(|v| v.name.name == name.name) {
                return Ref::Value;
            }
        }
        if !matches!(d.kind, DefKind::Record | DefKind::Choice | DefKind::Distinct) {
            return Ref::Value;
        }
        let found = self.table(m).and_then(|t| t.methods.get(&tname)).and_then(|ms| ms.get(&name.name)).copied();
        match found {
            Some(md) if md.type_fn => {
                if m != self.m && !md.public {
                    let at = loc(w, md.file, md.pos);
                    self.report(
                        diag("X0171", name.pos, format!("`{tname}.{}` is not `pub`, so other modules cannot use it", name.name))
                            .hint(format!("add `pub` in front of the declaration at {at}")),
                    );
                    return Ref::Error;
                }
                Ref::Value
            }
            Some(_) => {
                self.report(
                    diag("X0170", name.pos, format!("`{}` is a method of `{tname}`; call it on a value", name.name))
                        .hint(format!("write `value.{}(...)`; `{tname}.name` only works for functions on the type and cases of a choice", name.name)),
                );
                Ref::Error
            }
            None if d.kind == DefKind::Choice && name.name == "all" => Ref::Value,
            None => {
                let what = if d.kind == DefKind::Choice { "case or function" } else { "function" };
                let mut cands: Vec<String> = Vec::new();
                if let ItemKind::Choice(c) = item_of(w, &d) {
                    cands.extend(c.variants.iter().map(|v| v.name.name.clone()));
                }
                if let Some(ms) = self.table(m).and_then(|t| t.methods.get(&tname)) {
                    cands.extend(ms.iter().filter(|(_, x)| x.type_fn).map(|(n, _)| n.clone()));
                }
                let mut dg = diag("X0170", name.pos, format!("{} `{tname}` has no {what} named `{}`", d.kind.label(), name.name));
                if let Some(h) = suggest(&name.name, &cands) {
                    dg = dg.hint(format!("did you mean `{h}`?")).fix(Fix {
                        line: name.pos.line,
                        col: name.pos.col,
                        len: name.name.chars().count() as u32,
                        replace: h,
                    });
                }
                self.report(dg);
                Ref::Error
            }
        }
    }

    fn fire(&mut self, action: &'w Expr, compensate: Option<&'w Expr>) {
        self.expr(action);
        if let Some(c) = compensate {
            // `compensate` 后面的 `it` 指 fire 的那个动作的结果（spec/modules.md 4.4）。
            self.scopes.push(vec![Local { name: "it".into(), pos: c.pos, what: None, reads: 0 }]);
            self.expr(c);
            self.scopes.pop();
        }
    }

    fn expr(&mut self, e: &'w Expr) {
        match &e.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Qty { .. }
            | ExprKind::Char(_)
            | ExprKind::Bool(_) | ExprKind::Unit => {}
            ExprKind::Str(segs) => {
                for s in segs {
                    if let StrSeg::Interp(x) = s {
                        self.expr(x);
                    }
                }
            }
            ExprKind::SelfRef => {
                if self.strand.is_none() {
                    self.report(diag("X0177", e.pos, "`self` can only be used in a strand").hint("`self` is the strand around it; outside a strand there is no `self`"));
                }
            }
            ExprKind::Name(_) | ExprKind::Field { .. } => self.value_path(e, false),
            ExprKind::Paren(x) | ExprKind::Do(x) => self.expr(x),
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::List(xs) => {
                for x in xs {
                    self.expr(x);
                }
            }
            ExprKind::Weave { strand: path, .. } => {
                let what = match self.type_path(path) {
                    Some(TypeTarget::Def(_, d)) if d.kind != DefKind::Strand => d.kind.label(),
                    Some(TypeTarget::Prelude | TypeTarget::Generic) => "type",
                    _ => return,
                };
                let shown = path.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(".");
                self.report(
                    diag("X0470", path[0].pos, format!("expected a strand after `weave`, found {what} `{shown}`"))
                        .hint("a test weaves a strand with `weave Strand` (testing.md 3.1)"),
                );
            }
            ExprKind::Record { ty, fields, rest } => {
                if let Some(old) = rest {
                    self.expr(old);
                }
                self.record_lit(ty, fields);
                for (_, v) in fields {
                    self.expr(v);
                }
            }
            ExprKind::Lambda { params, body } => {
                self.push();
                for p in params {
                    self.bind(p, None);
                }
                self.separate_labels(|cx| cx.expr(body));
                self.pop();
            }
            ExprKind::If { arms, else_ } => {
                for (c, x) in arms {
                    self.push();
                    self.cond(c);
                    self.expr(x);
                    self.pop();
                }
                self.expr(else_);
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for arm in arms {
                    self.push();
                    self.pattern(&arm.pat);
                    if let Some(g) = &arm.guard {
                        self.expr(g);
                    }
                    match &arm.body {
                        ArmBody::Expr(x) => self.expr(x),
                        ArmBody::Block(b) => self.block(b),
                    }
                    self.pop();
                }
            }
            ExprKind::Call { callee, args } => {
                if matches!(callee.kind, ExprKind::Name(_) | ExprKind::Field { .. }) {
                    self.value_path(callee, true);
                } else {
                    self.expr(callee);
                }
                for a in args {
                    self.expr(&a.value);
                }
            }
            ExprKind::Index { base, args } => {
                self.expr(base);
                for a in args {
                    self.type_arg(a);
                }
            }
            ExprKind::Reweave(path) => {
                if self.strand.is_none() {
                    self.report(
                        diag("X0170", e.pos, "`replace self` can only be used in a strand: there is no `self` here").hint("write it in a tool or function of a strand; top-level functions and tests do not belong to a strand"),
                    );
                }
                self.expr(path);
            }
            ExprKind::Replace(deps) => {
                if self.strand.is_none() {
                    self.report(diag("X0170", e.pos, "`reweave` can only be used in a strand").hint("write it in a tool or function of a strand; top-level functions and tests do not belong to a strand"));
                }
                for (k, path) in deps {
                    if self.strand.is_some() {
                        self.reweave_target(k);
                    }
                    self.expr(path);
                }
            }
            ExprKind::Plug(ops) => {
                if self.strand.is_none() {
                    self.report(diag("X0170", e.pos, "`reweave` can only be used in a strand").hint("write it in a tool or function of a strand; top-level functions and tests do not belong to a strand"));
                }
                ops.iter().for_each(|(_, x)| self.expr(x));
            }
            ExprKind::Try { inner, context } => {
                self.expr(inner);
                if let Some(c) = context {
                    self.expr(c);
                }
            }
            ExprKind::WaitField { field, old, within } => {
                self.expr(field);
                self.expr(old);
                if let Some(x) = within {
                    self.expr(x);
                }
            }
            ExprKind::Pay { call, within } => {
                self.expr(call);
                for x in within {
                    self.expr(x);
                }
            }
            ExprKind::Fire { action, compensate } => self.fire(action, compensate.as_deref()),
            ExprKind::Together(items) => {
                for (_, x) in items {
                    self.expr(x);
                }
            }
            ExprKind::TogetherFor { var, iter, limit, body } => {
                self.expr(iter);
                if let Some(l) = limit {
                    self.expr(l);
                }
                self.push();
                self.bind(var, None);
                self.expr(body);
                self.pop();
            }
        }
    }

    /// 方括号里的一项：类型参数（`decode[net.Header]`、`decode[List[Item]]`）或者下标。类型的名字以大写字母开头，
    /// 值的名字不会，所以看得出是哪一种。
    fn type_arg(&mut self, a: &'w Expr) {
        let path = |e: &Expr| match &e.kind {
            ExprKind::Name(n) if is_upper(n) => Some(vec![Ident { name: n.clone(), pos: e.pos }]),
            ExprKind::Field { base, name } if is_upper(&name.name) => match &base.kind {
                ExprKind::Name(m) => Some(vec![Ident { name: m.clone(), pos: base.pos }, name.clone()]),
                _ => None,
            },
            _ => None,
        };
        if let Some(p) = path(a) {
            self.type_path(&p);
        } else if let ExprKind::Index { base, args } = &a.kind {
            match path(base) {
                Some(p) => {
                    self.type_path(&p);
                    for x in args {
                        self.type_arg(x);
                    }
                }
                None => self.expr(a),
            }
        } else {
            self.expr(a);
        }
    }

    /// 需要值的地方写了名字或 `a.b` 链。`callee` 为 true 时允许区分类型（`UserId(7)`，types.md 1.2）。
    fn value_path(&mut self, e: &'w Expr, callee: bool) {
        match self.path_ref(e) {
            Ref::Value | Ref::Error => {}
            Ref::Type(TypeTarget::Def(_, d)) if callee && d.kind == DefKind::Distinct => {}
            Ref::Type(t) => {
                let name = match &e.kind {
                    ExprKind::Name(n) => n.as_str(),
                    _ => "",
                };
                let hint = match t {
                    TypeTarget::Prelude if callee => habits::cast(name),
                    TypeTarget::Def(_, d) if callee && d.kind == DefKind::Record && !name.is_empty() => {
                        Some(format!("write a record with braces and the name of each field: `{name} {{ field: value }}`"))
                    }
                    _ => None,
                };
                self.report(
                    diag("X0175", e.pos, "expected a value, found a type")
                        .hint(hint.unwrap_or_else(|| "write a record as `Type { field: value }`, a case of a choice as `Type.case`, and a distinct type as `Type(value)`".into())),
                );
            }
            Ref::Module(_) => {
                self.report(diag("X0175", e.pos, "expected a value, found a module").hint("write a declaration of a module as `module.name`"));
            }
        }
    }

    fn record_lit(&mut self, ty: &[Ident], fields: &[(Ident, Expr)]) {
        self.record_fields(ty, fields.iter().map(|(id, _)| id));
    }

    /// `类型 { 字段... }`：类型是不是记录，有没有这些字段。
    fn record_fields<'i>(&mut self, ty: &[Ident], fields: impl Iterator<Item = &'i Ident>) {
        let Some(target) = self.type_path(ty) else { return };
        let shown = ty.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(".");
        let pos = ty[0].pos;
        match target {
            TypeTarget::Def(_, d) => {
                let ItemKind::Record(r) = item_of(self.w, &d) else {
                    self.report(diag("X0175", pos, format!("expected a record, found {} `{shown}`, so `{shown} {{ ... }}` is not possible", d.kind.label())));
                    return;
                };
                let names: Vec<String> = r.fields.iter().map(|f| f.name.name.clone()).collect();
                for id in fields {
                    if !names.contains(&id.name) {
                        let mut dg = diag("X0170", id.pos, format!("record `{shown}` has no field named `{}`", id.name));
                        if let Some(h) = suggest(&id.name, &names) {
                            dg = dg.hint(format!("did you mean `{h}`?")).fix(Fix {
                                line: id.pos.line,
                                col: id.pos.col,
                                len: id.name.chars().count() as u32,
                                replace: h,
                            });
                        }
                        self.report(dg);
                    }
                }
            }
            TypeTarget::Prelude | TypeTarget::Generic => {
                self.report(diag("X0175", pos, format!("`{shown}` is not a record, so `{shown} {{ ... }}` is not possible")));
            }
        }
    }

    fn pattern(&mut self, p: &'w Pattern) {
        match p {
            Pattern::Wild(_) => {}
            Pattern::Lit(e) => self.expr(e),
            Pattern::Range { lo, hi, .. } => {
                self.expr(lo);
                self.expr(hi);
            }
            Pattern::Record { ty, fields, .. } => {
                self.record_fields(ty, fields.iter().map(|(id, _)| id));
                for (_, p) in fields {
                    self.pattern(p);
                }
            }
            Pattern::List { items, rest, .. } => {
                // 中间那段的名字按写的次序登记。
                for (k, p) in items.iter().enumerate() {
                    if let Some((at, Some(id))) = rest.as_ref().filter(|(at, _)| *at == k) {
                        let _ = at;
                        self.bind(id, Some("match binding"));
                    }
                    self.pattern(p);
                }
                if let Some((_, Some(id))) = rest.as_ref().filter(|(at, _)| *at == items.len()) {
                    self.bind(id, Some("match binding"));
                }
            }
            Pattern::Or(ps) => {
                // 第一个照常登记名字；后面的只查写法，名字由类型检查对照（X0313）。
                self.pattern(&ps[0]);
                let was = std::mem::replace(&mut self.or_again, true);
                for p in &ps[1..] {
                    self.pattern(p);
                }
                self.or_again = was;
            }
            Pattern::Name { path, args } => {
                if path.len() == 1 && args.is_none() && crate::ty::is_prelude_err(&path[0].name) {
                    // 预置的错误：不是新名字。
                } else if path.len() == 1 {
                    let id = &path[0];
                    let from = self.variants.get(&id.name);
                    if args.is_some() || from.is_some() {
                        // 只为了写分支而 `use` 的模块也算用到了，类型是推断出来的，别处不一定写到它的名字。
                        for alias in from.into_iter().flatten() {
                            if let Some(u) = self.uses.get_mut(alias) {
                                u.used = true;
                            }
                        }
                        if from.is_none() {
                            let cands: Vec<String> = self.variants.keys().cloned().collect();
                            let mut dg = diag("X0170", id.pos, format!("there is no case named `{}`", id.name));
                            if let Some(h) = suggest(&id.name, &cands) {
                                dg = dg.hint(format!("did you mean `{h}`?")).fix(Fix {
                                    line: id.pos.line,
                                    col: id.pos.col,
                                    len: id.name.chars().count() as u32,
                                    replace: h,
                                });
                            }
                            self.report(dg);
                        }
                    } else {
                        self.bind(id, Some("match binding"));
                    }
                } else {
                    let (ty, last) = path.split_at(path.len() - 1);
                    let last = &last[0];
                    if let Some(target) = self.type_path(ty) {
                        let shown = ty.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(".");
                        match target {
                            TypeTarget::Def(_, d) => match item_of(self.w, &d) {
                                ItemKind::Choice(c) => {
                                    if !c.variants.iter().any(|v| v.name.name == last.name) {
                                        self.report(diag("X0170", last.pos, format!("choice `{shown}` has no case named `{}`", last.name)));
                                    }
                                }
                                _ => self.report(diag("X0175", ty[0].pos, format!("`{shown}` is not a choice, so it has no cases"))),
                            },
                            TypeTarget::Generic => self.report(diag("X0175", ty[0].pos, format!("`{shown}` is not a choice, so it has no cases"))),
                            TypeTarget::Prelude => {}
                        }
                    }
                }
                if let Some(args) = args {
                    for a in args {
                        self.pattern(a);
                    }
                }
            }
        }
    }
}

/// 在候选名字里找拼写最接近的一个：大小写风格相同，编辑距离不超过名字长度的三分之一（至少 1）。
pub(crate) fn suggest(name: &str, cands: &[String]) -> Option<String> {
    let limit = (name.chars().count() / 3).max(1);
    let mut best: Option<(usize, &String)> = None;
    let mut tie = false;
    for c in cands {
        if c == name || is_upper(c) != is_upper(name) {
            continue;
        }
        let d = edit_distance(name, c);
        if d > limit {
            continue;
        }
        match best {
            Some((bd, bc)) if d > bd || (d == bd && bc == c) => {}
            Some((bd, _)) if d == bd => tie = true,
            _ => {
                best = Some((d, c));
                tie = false;
            }
        }
    }
    match best {
        Some((_, c)) if !tie => Some(c.clone()),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 检查一个文件，返回诊断码。`name` 以 `_test` 结尾时是测试文件。
    pub(crate) fn codes(name: &str, text: &str) -> Vec<&'static str> {
        let dir = std::env::temp_dir().join(format!("x_resolve_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(if name.ends_with("_test") { "a_test.x" } else { "a.x" });
        std::fs::write(&file, text).unwrap();
        let report = crate::check_paths(&[file.to_str().unwrap()]).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        report.diags.iter().map(|d| d.diag.code).collect()
    }

    /// `weave` 后面写了别的东西。预置的类型以前不报错。
    #[test]
    fn only_strands_can_be_woven() {
        let test = |what: &str| format!("record R {{\n    a: I64\n}}\n\ntest \"织\" {{\n    const a = weave {what}\n    a.stop()\n}}\n");
        assert_eq!(codes("weave_record_test", &test("R")), ["X0470"]);
        assert_eq!(codes("weave_prelude_test", &test("U8")), ["X0470"]);
    }

    /// 类型是推断出来的值，写它的分支：换线的结果不用 `use`，写了也不算多余；别的模块要 `use`，用到分支就算用到。
    #[test]
    fn branches_of_inferred_types() {
        let swap = |used: &str, branch: &str| {
            format!(
                "{used}\n/// 主控线。\nstrand Main @1 {{\n    /// 换。\n    /// path: 镜像\n    tool swap(path: String) -> String uses reweave {{\n        \
                 const r = reweave {{\n            replace self with path\n        }}\n        return match r {{\n            ok(_) => \"好\"\n            \
                 err({branch}) => \"坏\"\n            err(_) => \"别的\"\n        }}\n    }}\n}}\n"
            )
        };
        assert!(codes("no_use", &swap("", "failed(_)")).is_empty());
        assert!(codes("no_use_plain", &swap("", "busy")).is_empty());
        assert!(codes("with_use", &swap("use std.upgrade\n", "failed(_)")).is_empty());
        assert_eq!(codes("typo", &swap("", "fialed(_)")), ["X0170"]);
        let plain = |used: &str| format!("{used}/// 说明。\npub fn f(r: Result[I64, String]) -> I64 {{\n    return match r {{\n        ok(n) => n\n        err(_) => 0\n    }}\n}}\n");
        assert_eq!(codes("unused", &plain("use std.upgrade\n\n")), ["X0162"]);
        // 没写 `reweave` 的文件，不会凭空认识这些分支。
        assert_eq!(codes("elsewhere", &plain("").replace("err(_)", "err(failed(_))")), ["X0170"]);
    }

    #[test]
    fn suggestions() {
        let c = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(suggest("lenght", &c(&["length", "width"])), Some("length".into()));
        assert_eq!(suggest("Piont", &c(&["Point", "point"])), Some("Point".into()));
        assert_eq!(suggest("ab", &c(&["xy"])), None);
        assert_eq!(suggest("cat", &c(&["bat", "hat"])), None);
    }
}
