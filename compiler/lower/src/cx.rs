//! 一个 XIR 单元的降级上下文：要生成的函数、只读数据、外部函数、诊断。

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use x_sema::check::Signature;
use x_sema::load::{FileId, World};
use x_sema::ty::{Ty, TypeId};
use x_sema::typed::{FnKey, Typed};
use x_syntax::ast::{ConstDecl, ItemKind, MemberKind, Pos, Strand};
use x_syntax::Diag;
use x_xir::{Data, Extern, Func, MType, Unit};

use crate::layout::{mangle, Types};

/// 降级暂不支持的写法。
pub const UNSUPPORTED: &str = "X1101";

/// 要生成的函数。
#[derive(Debug, Clone)]
pub enum Job {
    /// 模块顶层的 `fn`、`act` 的 forward、方法、类型上的函数。`targs` 是泛型参数的实际类型。
    Item { file: FileId, item: usize, targs: Vec<Ty> },
    /// 模块顶层的 `act` 的 backward。
    ItemBwd { file: FileId, item: usize, targs: Vec<Ty> },
    /// 线里的 `fn`、`act` 的 forward、工具（返回 `Preview` 的除外）。
    Member { idx: usize },
    /// 线里的 `act` 的 backward。
    MemberBwd { idx: usize },
    /// 宿主调用线里的成员的入口（`entry`）：接口的 `fn` 成员、`act` 的 forward、普通工具。
    Entry { idx: usize },
    /// 宿主调用 `act` 的 backward 的入口。
    EntryBwd { idx: usize },
    /// 返回 `Preview` 的工具的草稿、提交。
    Draft { idx: usize },
    Apply { idx: usize },
    /// v0.2：会等待的函数的 `step local` 版本（xir.md 13.1），由别的状态机调用。
    /// `Item`、`Member` 仍然生成：不是状态机的代码（撤销、草稿等）调用它们时阻塞地等。
    ItemStep { file: FileId, item: usize, targs: Vec<Ty> },
    MemberStep { idx: usize },
    /// v0.2：会等待的 backward 的 `step local` 版本，由撤销的 `step body` 调用（xir.md 13.6）。
    ItemBwdStep { file: FileId, item: usize, targs: Vec<Ty> },
    MemberBwdStep { idx: usize },
    /// v0.2：线的 `migrate` 的体（xir.md 6.3），由 `migrate` 的 `entry` 函数调用。参数是 `old`，结果是 keep 现在的类型。
    Migrate { idx: usize },
}

impl Job {
    /// 这个函数的 `step local` 版本（只有普通的函数、方法、`act` 的 forward、线里的 `fn`、工具有）。
    pub fn stepped(&self) -> Option<Job> {
        match self {
            Job::Item { file, item, targs } => Some(Job::ItemStep { file: *file, item: *item, targs: targs.clone() }),
            Job::Member { idx } => Some(Job::MemberStep { idx: *idx }),
            Job::ItemBwd { file, item, targs } => Some(Job::ItemBwdStep { file: *file, item: *item, targs: targs.clone() }),
            Job::MemberBwd { idx } => Some(Job::MemberBwdStep { idx: *idx }),
            _ => None,
        }
    }
}

/// 正在降级的线。
pub struct StrandCx<'w> {
    pub file: FileId,
    /// 线是文件里的第几项（`Typed::may_wait` 用它定位成员）。
    pub item: usize,
    pub ast: &'w Strand,
    pub id: TypeId,
    /// 线的全名。
    pub full: String,
    /// 状态区里的字段（`var`、`keep`）：偏移和类型。
    pub fields: HashMap<String, (u64, Ty)>,
    /// v0.2：每个 keep 的标志在状态区里的偏移（xir.md 6.3）。标志非零时织入不再求初始值。
    pub keep_flags: HashMap<String, u64>,
    /// 线的 `const`。
    pub consts: HashMap<String, &'w ConstDecl>,
    /// 依赖：键 → 接口或膜的类型（`Ty::Iface` / `Ty::Membrane`）。
    pub needs: HashMap<String, Ty>,
    /// 提供：键 → 接口的类型。
    pub gives: HashMap<String, Ty>,
    /// 线里的 `fn` / `act` / `tool`：名字 → 成员序号。
    pub callables: HashMap<String, usize>,
    /// 用 `host.act` 调用过的依赖成员、用 `<~` 写过的膜字段（线的头部要列出）。
    pub acts: BTreeSet<(String, String)>,
    pub writes: BTreeSet<(String, String)>,
    /// 状态区的末尾：字段后面是降级加的隐藏位置（嵌套 `during` 的捕获和标记，spec/xir.md 12.4）。
    pub state_end: u64,
    pub state_align: u64,
    /// 正在降级的 `during` 体的路径（织入体是空路径）。
    pub cur_during: Vec<String>,
    /// 写在织入体或 `during` 体里的 `during`：路径 → 标记的偏移、捕获的名字（名字、类型、偏移）。
    pub inner_durings: HashMap<Vec<String>, InnerDuring>,
}

/// 写在织入体或 `during` 体里的 `during` 用到的隐藏位置。
#[derive(Debug, Clone, Default)]
pub struct InnerDuring {
    /// `i32` 标记：外层这一次执行到了这个 `during` 语句。
    pub flag: u64,
    pub caps: Vec<(String, Ty, u64)>,
}

impl StrandCx<'_> {
    /// 在状态区末尾分配一个隐藏位置。
    pub fn hidden(&mut self, size: u64, align: u64) -> u64 {
        let off = crate::layout::up(self.state_end, align.max(1));
        self.state_end = off + size;
        self.state_align = self.state_align.max(align.max(1));
        off
    }
}

impl StrandCx<'_> {
    pub fn member(&self, i: usize) -> &MemberKind {
        &self.ast.members[i].kind
    }
}

pub struct Cx<'a, 'c, 'w> {
    pub w: &'w World,
    pub typed: &'a Typed,
    pub tys: Types<'c, 'w>,
    pub unit: Unit,
    /// 已经要过的函数（名字）。
    wanted: HashSet<String>,
    pub queue: VecDeque<(String, Job)>,
    data: HashMap<(Vec<u8>, bool), String>,
    /// 写进单元的源文件：文件 → 编号（xir.md 13.12）。
    sources: HashMap<FileId, u32>,
    externs: HashSet<String>,
    /// 已经生成的辅助函数。
    pub helpers: HashSet<String>,
    pub diags: Vec<(FileId, Diag)>,
    pub st: Option<StrandCx<'w>>,
    /// 返回的值是不是新做的（moves.rs）；正在降级的函数是不是。
    pub news: HashMap<FnKey, bool>,
    pub giving: bool,
    counter: u32,
    /// 正在降级的代码所在的文件（报诊断用）。
    pub file: FileId,
    /// 产出 xir 0.2：会等待的代码编译成状态机（xir.md 第 13 节）。
    pub v2: bool,
    /// 给 `x test` 用：有 `act` 的线带上字段表（xir.md 6.3a）。
    pub tests: bool,
    /// 调用 `step local` 函数时给它分配的帧：要等它降级完才知道大小。调用方的函数名、写着大小的 `iconst` 的值、被调用的函数名。
    pub frame_fixups: Vec<(String, x_xir::Value, String)>,
    /// 降级完的循环，和只由宿主调用的入口（rounds.rs）。
    pub loops: Vec<crate::rounds::Loop>,
    pub entries: HashSet<String>,
    /// 正在降级测试单元（xir.md 第 14 节）：一边降级一边收集它的头部。
    pub tc: Option<crate::testunit::TestCx>,
}

impl<'a, 'c, 'w> Cx<'a, 'c, 'w> {
    pub fn new(w: &'w World, typed: &'a Typed, tys: Types<'c, 'w>, name: &str, library: bool) -> Self {
        let unit = Unit { name: name.to_string(), library, ..Unit::default() };
        Cx {
            w,
            typed,
            tys,
            unit,
            wanted: HashSet::new(),
            queue: VecDeque::new(),
            data: HashMap::new(),
            sources: HashMap::new(),
            externs: HashSet::new(),
            helpers: HashSet::new(),
            diags: Vec::new(),
            st: None,
            news: HashMap::new(),
            giving: false,
            counter: 0,
            file: 0,
            v2: false,
            tests: false,
            frame_fixups: Vec::new(),
            loops: Vec::new(),
            entries: HashSet::new(),
            tc: None,
        }
    }

    /// 在 v0.2 的状态机里调用这个函数时要不要用它的 `step local` 版本：它会等待（sema 的 `Typed::may_wait`；
    /// backward 单看它自己的体）。
    pub fn may_wait(&self, job: &Job) -> bool {
        if !self.v2 {
            return false;
        }
        match job {
            Job::ItemBwd { file, item, .. } => {
                return match self.item_kind(*file, *item) {
                    Some(ItemKind::Act(a)) => x_sema::waits::block_waits(self.typed, *file, None, &a.backward),
                    _ => false,
                };
            }
            Job::MemberBwd { idx } => {
                return match &self.st {
                    Some(st) => match st.member(*idx) {
                        MemberKind::Act(a) => x_sema::waits::block_waits(self.typed, st.file, Some(st.item), &a.backward),
                        _ => false,
                    },
                    None => false,
                };
            }
            _ => {}
        }
        let k = match job {
            Job::Item { file, item, .. } => x_sema::typed::FnKey::Item { file: *file, item: *item },
            Job::Member { idx } => match &self.st {
                Some(st) => x_sema::typed::FnKey::Member { file: st.file, strand: st.item, member: *idx },
                None => return false,
            },
            _ => return false,
        };
        self.typed.may_wait.contains(&k)
    }

    pub fn diag(&mut self, code: &'static str, pos: Pos, msg: impl Into<String>) {
        let f = self.file;
        let d = Diag::new(code, pos.line, pos.col, msg);
        if !self.diags.iter().any(|(g, x)| *g == f && x.line == d.line && x.col == d.col && x.message == d.message) {
            self.diags.push((f, d));
        }
    }

    /// 一个新的序号（生成 thunk、branch 等函数的名字用）。
    pub fn fresh_id(&mut self) -> u32 {
        self.counter += 1;
        self.counter
    }

    pub fn add_func(&mut self, f: Func) {
        self.unit.funcs.push(f);
    }

    /// 只读数据：相同的内容只放一份。返回名字。
    pub fn data(&mut self, bytes: &[u8], text: bool) -> String {
        if let Some(n) = self.data.get(&(bytes.to_vec(), text)) {
            return n.clone();
        }
        let name = format!("str.{}", self.data.len());
        self.unit.data.push(Data { name: name.clone(), bytes: bytes.to_vec(), text, pos: x_xir::Pos::default() });
        self.data.insert((bytes.to_vec(), text), name.clone());
        name
    }

    /// 正在降级的文件在单元里的编号，第一次用到时登记。
    pub fn source(&mut self) -> u32 {
        let f = self.file;
        if let Some(&n) = self.sources.get(&f) {
            return n;
        }
        let n = self.unit.sources.len() as u32;
        self.unit.sources.push(x_xir::Source { path: self.w.source_name(f), pos: x_xir::Pos::default() });
        self.sources.insert(f, n);
        n
    }

    /// 声明一个外部函数（标准库的原生部分，spec/xir.md 第 12 节）。
    pub fn extern_(&mut self, name: &str, params: &[MType], rets: &[MType]) {
        if self.externs.insert(name.to_string()) {
            self.unit.externs.push(Extern { name: name.to_string(), params: params.to_vec(), rets: rets.to_vec(), pos: x_xir::Pos::default() });
        }
    }

    /// 模块的全名，写成函数名里用的样子（layout::sym）。
    pub fn module_name(&self, file: FileId) -> String {
        crate::layout::sym(&self.w.modules[self.w.files[file].module].name)
    }

    fn item_kind(&self, file: FileId, item: usize) -> Option<&'w ItemKind> {
        self.w.files[file].ast.as_ref().map(|a| &a.items[item].kind)
    }

    /// 函数在单元里的名字。
    pub fn job_name(&mut self, job: &Job) -> String {
        match job {
            Job::Item { file, item, targs } | Job::ItemBwd { file, item, targs } | Job::ItemStep { file, item, targs } | Job::ItemBwdStep { file, item, targs } => {
                let m = self.module_name(*file);
                let base = match self.item_kind(*file, *item) {
                    Some(ItemKind::Fn(fd)) => {
                        let owner = match &fd.owner {
                            Some(x_syntax::ast::FnOwner::Receiver { ty, .. }) => {
                                ty.terms.first().and_then(|t| t.path.last()).map(|p| p.name.clone())
                            }
                            Some(x_syntax::ast::FnOwner::Type(id)) => Some(id.name.clone()),
                            None => None,
                        };
                        match owner {
                            Some(o) => format!("{m}.{o}.{}", fd.sig.name.name),
                            None => format!("{m}.{}", fd.sig.name.name),
                        }
                    }
                    Some(ItemKind::Act(a)) => format!("{m}.{}", a.sig.name.name),
                    _ => format!("{m}.item{item}"),
                };
                let mut n = base;
                if !targs.is_empty() {
                    let text = targs.iter().map(|t| self.tys.canon(t)).collect::<Vec<_>>().join(", ");
                    n = format!("{n}.{}", mangle(&text));
                }
                match job {
                    Job::ItemBwd { .. } => n.push_str(".backward"),
                    Job::ItemStep { .. } => n.push_str(".step"),
                    Job::ItemBwdStep { .. } => n.push_str(".backward.step"),
                    _ => {}
                }
                n
            }
            Job::Member { idx }
            | Job::MemberBwd { idx }
            | Job::Entry { idx }
            | Job::EntryBwd { idx }
            | Job::Draft { idx }
            | Job::Apply { idx }
            | Job::MemberStep { idx }
            | Job::MemberBwdStep { idx } => {
                let st = self.st.as_ref().expect("members of a strand are only lowered in the unit of the strand");
                let name = match st.member(*idx) {
                    MemberKind::Fn(fd) => fd.sig.name.name.clone(),
                    MemberKind::Act(a) => a.sig.name.name.clone(),
                    MemberKind::Tool(t) => t.name.name.clone(),
                    _ => format!("member{idx}"),
                };
                let base = format!("{}.{name}", st.full);
                match job {
                    Job::MemberBwd { .. } => format!("{base}.backward"),
                    Job::Entry { .. } => format!("{base}.entry"),
                    Job::EntryBwd { .. } => format!("{base}.backward.entry"),
                    Job::Draft { .. } => format!("{base}.draft"),
                    Job::Apply { .. } => format!("{base}.apply"),
                    Job::MemberStep { .. } => format!("{base}.step"),
                    Job::MemberBwdStep { .. } => format!("{base}.backward.step"),
                    _ => base,
                }
            }
            Job::Migrate { idx } => {
                let st = self.st.as_ref().expect("migrate is only lowered in the unit of the strand");
                let keep = match st.member(*idx) {
                    MemberKind::Migrate(mg) => mg.keep.name.clone(),
                    _ => String::new(),
                };
                format!("{}.migrate.{keep}.{idx}", st.full)
            }
        }
    }

    /// 要一个函数：第一次要时排进队列。返回它的名字。
    pub fn want(&mut self, job: Job) -> String {
        let name = self.job_name(&job);
        if self.wanted.insert(name.clone()) {
            self.queue.push_back((name.clone(), job));
        }
        name
    }

    /// 函数的签名（X 的类型）：已代入泛型参数。
    pub fn job_sig(&mut self, job: &Job) -> (Signature, HashMap<String, Ty>) {
        match job {
            Job::Item { file, item, targs } | Job::ItemBwd { file, item, targs } | Job::ItemStep { file, item, targs } | Job::ItemBwdStep { file, item, targs } => {
                let sig = self.tys.q.item_sig(*file, *item);
                let map: HashMap<String, Ty> = sig.generics.iter().map(|(g, _)| g.clone()).zip(targs.iter().cloned()).collect();
                let sig = subst_sig(&sig, &map);
                (sig, map)
            }
            Job::Member { idx }
            | Job::MemberBwd { idx }
            | Job::Entry { idx }
            | Job::EntryBwd { idx }
            | Job::Draft { idx }
            | Job::Apply { idx }
            | Job::MemberStep { idx }
            | Job::MemberBwdStep { idx } => {
                let st = self.st.as_ref().expect("members of a strand are only lowered in the unit of the strand");
                let (file, ast) = (st.file, st.ast);
                let sig = self.tys.q.member_sig(file, &ast.members[*idx].kind);
                (sig, HashMap::new())
            }
            Job::Migrate { idx } => {
                let st = self.st.as_ref().expect("migrate is only lowered in the unit of the strand");
                let (file, ast) = (st.file, st.ast);
                let MemberKind::Migrate(mg) = &ast.members[*idx].kind else { return (Signature::default(), HashMap::new()) };
                let ret = st.fields.get(&mg.keep.name).map(|(_, t)| t.clone()).unwrap_or(Ty::Unknown);
                let from = self.tys.q.conv(file, &mg.from, &[]);
                let sig = Signature { label: "migrate".into(), params: vec![(mg.binding.name.clone(), from)], ret, ..Signature::default() };
                (sig, HashMap::new())
            }
        }
    }
}

/// 把签名里的泛型参数换成实际类型。
pub fn subst_sig(s: &Signature, m: &HashMap<String, Ty>) -> Signature {
    let mut s = s.clone();
    for (_, t) in s.params.iter_mut() {
        *t = t.subst(m);
    }
    s.ret = s.ret.subst(m);
    s.recv = s.recv.as_ref().map(|r| r.subst(m));
    s
}
