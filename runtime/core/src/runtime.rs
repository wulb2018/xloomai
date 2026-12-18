//! 运行时核心：线、效应账本、依赖表与生命周期规则。
//!
//! 与论文的对应关系：
//! - `Strand` ≈ 定义 49 的线：依赖规格 R（`needs`）、提供 P（`gives`）、生命周期状态、
//!   累加器（`acc`，逆操作栈）、committed view（`committed`）、退役标记（`retired`）。
//! - 依赖表不单独存储，而是由所有 Active 线各自的 `table` 拼成（式 46）。
//! - `next_step` 依次尝试 L-Leave、L-Unload（带"无人依赖"守卫）、L-Begin、O-Remove。
//!   同轮就绪的 L-Iter 可并行执行，按线编号提交结果。
//! - 激活是同步调用线的 `activate`；它经 HostApi 做的每件事都登记进累加器。
//!   失败时按论文 4.4 节"Failure"扩展回滚已做的部分，线进入 Failed。

use crate::desk::{CommitError, Desk, Permit, Preview};
use crate::guard::{self, Fault};
use crate::iface::{self, IfaceInfo};
use crate::loader::{Image, Library, LoaderKind, ShadowDir};
use crate::mapper::MappedImage;
use crate::region::Region;
use crate::sync::{Locked, OrchLock};
use crate::tools::{CallError, ToolRef, ToolTable};
use crate::wake::{self, Wakeups};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use x_abi::{
    ApplyFn, DraftFn, HostApi, IfaceDesc, InverseFn, Port, StrandDesc, ToolFn, XStr, DONE,
    ERR_BAD_CTX, ERR_BAD_POINTER, ERR_DUPLICATE, ERR_FAULT, ERR_IFACE, ERR_NOT_GIVEN, ERR_STACK,
    ERR_UNAVAILABLE, ERR_UNDECLARED, OK, PENDING, YIELD,
};
use x_execution::{CallQueue, Effects, QueueError};

pub type StrandId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Inactive,
    Loading,
    Active,
    Unloading,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Inserted {
        id: StrandId,
        name: String,
    },
    Begin {
        id: StrandId,
        name: String,
    },
    Activated {
        id: StrandId,
        name: String,
    },
    /// 分步激活走了一步，还有下一步（L-Iter）。
    Iter {
        id: StrandId,
        name: String,
    },
    /// 分步激活在等外部事件。
    Pending {
        id: StrandId,
        name: String,
    },
    /// 激活进行到一半依赖变了（L-Divert）：不再继续，已做的部分随后撤销。
    Diverted {
        id: StrandId,
        name: String,
    },
    /// 事务提交：新成员全部激活成功，旧镜像已关闭。
    Committed {
        members: Vec<StrandId>,
    },
    /// 事务回滚：有新成员失败，全部新成员已撤下，旧版本已重新插入。
    RolledBack {
        members: Vec<StrandId>,
    },
    Leave {
        id: StrandId,
        name: String,
    },
    Deactivated {
        id: StrandId,
        name: String,
        inverses: usize,
    },
    Failed {
        id: StrandId,
        name: String,
        code: i32,
    },
    Violation {
        id: StrandId,
        name: String,
        key: String,
        code: i32,
    },
    Log {
        id: StrandId,
        name: String,
        msg: String,
    },
    /// 线代码出故障（panic / 硬件异常）。`name` 是出错指令所在的线。
    Fault {
        id: StrandId,
        name: String,
        detail: String,
    },
    /// `unmapped`：镜像是否确认已解除映射；None 表示镜像被热替换暂时保留。
    Removed {
        id: StrandId,
        name: String,
        unmapped: Option<bool>,
    },
}

enum Inverse {
    Host(Effects),
    Withdraw(String),
    Tool(String),
    Custom { f: InverseFn, data: *mut c_void },
}

struct Need {
    key: String,
    optional: bool,
    iface: IfaceInfo,
}

struct Give {
    key: String,
    iface: IfaceInfo,
}

struct Strand {
    name: String,
    lib: Option<Image>,
    desc: *const StrandDesc,
    needs: Vec<Need>,
    gives: Vec<Give>,
    state: State,
    committed: Option<BTreeMap<String, StrandId>>,
    acc: Vec<Inverse>,
    calls: Arc<CallQueue>,
    region: Option<Region>,
    table: HashMap<String, *const c_void>,
    retired: bool,
    /// 出过故障：先按正常顺序拆除（消费方先走），之后停在 Failed。
    faulted: Option<String>,
    /// 分步激活的帧（在本线内存区里，随内存区回收）。
    frame: *mut u8,
    /// Loading 中、在等唤醒。
    pending: bool,
    /// 本次激活的唤醒令牌（0 表示没有进行中的激活）。
    token: u64,
}

// 线里的裸指针指向线镜像与内存区，归运行时独占管理；跨线程访问都在 Inner 的锁之下。
unsafe impl Send for Strand {}

struct Inner {
    strands: BTreeMap<StrandId, Strand>,
    next_id: StrandId,
    events: Vec<Event>,
    txns: Vec<Txn>,
}

/// 进行中的事务：新成员全部激活成功才提交（关闭旧镜像）；任何一个失败就整体回滚
/// （退役全部新成员，等它们拆完，再把旧镜像重新插入）。
struct Txn {
    members: Vec<StrandId>,
    fallbacks: Vec<Image>,
    rolling_back: bool,
}

// 旧镜像只在编排线程上关闭或重新插入。
unsafe impl Send for Txn {}

/// 事务里的一项变更。
pub enum Change<'a> {
    Insert(&'a Path),
    Replace(StrandId, &'a Path),
    Retire(StrandId),
}

enum Step {
    Leave(StrandId),
    Unload(StrandId),
    Begin(StrandId, BTreeMap<String, StrandId>),
    Divert(StrandId),
    /// 本轮所有可以走一步的激活（可并行执行）。
    Iter(Vec<StrandId>),
    Remove(StrandId),
}

impl Inner {
    /// key 当前由哪个 Active 线提供（论文：只有 Active 线的绑定才算数）。
    fn provider_of(&self, key: &str, except: StrandId) -> Option<StrandId> {
        self.strands
            .iter()
            .find(|(id, f)| **id != except && f.state == State::Active && f.table.contains_key(key))
            .map(|(id, _)| *id)
    }

    /// 目标视图（定义 53）：退役或依赖不满足时为 None。
    fn target(&self, id: StrandId) -> Option<BTreeMap<String, StrandId>> {
        let f = &self.strands[&id];
        if f.retired || f.state == State::Failed || f.faulted.is_some() {
            return None;
        }
        let mut view = BTreeMap::new();
        for n in &f.needs {
            match self.provider_of(&n.key, id) {
                Some(p) => {
                    view.insert(n.key.clone(), p);
                }
                None if n.optional => {}
                None => return None,
            }
        }
        Some(view)
    }

    /// 是否仍有别的已安装线把 key 解析到它身上（定义 54，L-Unload 的守卫）。
    fn relied(&self, id: StrandId) -> bool {
        self.strands.iter().any(|(gid, g)| {
            *gid != id
                && g.committed
                    .as_ref()
                    .is_some_and(|c| c.values().any(|p| *p == id))
        })
    }

    fn next_step(&self) -> Option<Step> {
        for (id, f) in &self.strands {
            if matches!(f.state, State::Active | State::Loading)
                && self.target(*id).as_ref() != f.committed.as_ref()
            {
                return Some(if f.state == State::Active {
                    Step::Leave(*id)
                } else {
                    Step::Divert(*id)
                });
            }
        }
        for (id, f) in &self.strands {
            if f.state == State::Unloading && !self.relied(*id) {
                return Some(Step::Unload(*id));
            }
        }
        for (id, f) in &self.strands {
            if f.state == State::Inactive {
                if let Some(view) = self.target(*id) {
                    return Some(Step::Begin(*id, view));
                }
            }
        }
        let runnable: Vec<StrandId> = self
            .strands
            .iter()
            .filter(|(_, f)| f.state == State::Loading && !f.pending)
            .map(|(id, _)| *id)
            .collect();
        if !runnable.is_empty() {
            return Some(Step::Iter(runnable));
        }
        for (id, f) in &self.strands {
            if f.retired && matches!(f.state, State::Inactive | State::Failed) {
                return Some(Step::Remove(*id));
            }
        }
        None
    }

    fn name(&self, id: StrandId) -> String {
        self.strands
            .get(&id)
            .map(|f| f.name.clone())
            .unwrap_or_default()
    }

    /// O-Insert 的装配期检查：提供不相交、接口兼容、无环。
    /// `except`：热替换时被换下的旧线，不参与比对。
    fn admit(
        &self,
        name: &str,
        needs: &[Need],
        gives: &[Give],
        except: Option<StrandId>,
    ) -> Result<(), String> {
        self.admit_set(
            &[Node { name, needs, gives }],
            &except.into_iter().collect(),
        )
    }

    /// 检查一组变更之后的**最终配置**：现有线去掉 `removed`，加上 `new`。
    /// 只检查涉及新线的关系——现有线之间的关系在它们各自插入时已经检查过。
    fn admit_set(&self, new: &[Node], removed: &HashSet<StrandId>) -> Result<(), String> {
        let old: Vec<Node> = self
            .strands
            .iter()
            .filter(|(id, _)| !removed.contains(id))
            .map(|(_, f)| Node {
                name: &f.name,
                needs: &f.needs,
                gives: &f.gives,
            })
            .collect();
        let all: Vec<&Node> = old.iter().chain(new.iter()).collect();
        for (i, a) in new.iter().enumerate() {
            let me = old.len() + i;
            let others = || {
                all.iter()
                    .enumerate()
                    .filter(move |(j, _)| *j != me)
                    .map(|(j, b)| (j >= old.len(), *b))
            };
            // 提供不相交：每个 key 只有一个可能的提供方。
            for (_, b) in others() {
                if let Some(g) = a
                    .gives
                    .iter()
                    .find(|g| b.gives.iter().any(|h| h.key == g.key))
                {
                    return Err(format!(
                        "线 {} 提供的 key `{}` 已由 {} 提供",
                        a.name, g.key, b.name
                    ));
                }
            }
            // 接口结构指纹：在装配期就把键名冲突和接口漂移挡下（论文 6.6 节）。
            // 头部声明是静态的，所以只要两两比对一次，之后无论谁先激活、谁后激活，接上的两端一定兼容。
            for (b_new, b) in others() {
                for n in a.needs {
                    if let Some(g) = b.gives.iter().find(|g| g.key == n.key) {
                        iface::accepts(&g.iface, &n.iface).map_err(|e| {
                            format!(
                                "线 {} 依赖的 `{}` 与提供方 {} 的接口不兼容：{e}",
                                a.name, n.key, b.name
                            )
                        })?;
                    }
                }
                for g in a.gives {
                    for n in b.needs.iter().filter(|n| n.key == g.key) {
                        let who = if b_new {
                            "同批的消费方"
                        } else {
                            "已安装的消费方"
                        };
                        iface::accepts(&g.iface, &n.iface).map_err(|e| {
                            format!(
                                "线 {} 提供的 `{}` 与{who} {} 不兼容：{e}",
                                a.name, g.key, b.name
                            )
                        })?;
                    }
                }
            }
            // 可选依赖到位时也会改变已提交的视图。漏掉这种环会导致双方反复拆出和激活。
            let provider = |key: &str| {
                all.iter()
                    .position(|b| b.gives.iter().any(|g| g.key == key))
            };
            let mut stack: Vec<(String, Vec<String>)> = a
                .needs
                .iter()
                .map(|n| (n.key.clone(), vec![n.key.clone()]))
                .collect();
            let mut seen: HashSet<usize> = HashSet::new();
            while let Some((key, path)) = stack.pop() {
                let Some(p) = provider(&key) else { continue };
                if p == me {
                    return Err(format!("线 {} 会造成依赖环：{}", a.name, path.join(" → ")));
                }
                if seen.insert(p) {
                    for n in all[p].needs {
                        let mut q = path.clone();
                        q.push(n.key.clone());
                        stack.push((n.key.clone(), q));
                    }
                }
            }
        }
        Ok(())
    }
}

/// 装配检查里的一个节点（现有线或待插入的新线）。
struct Node<'a> {
    name: &'a str,
    needs: &'a [Need],
    gives: &'a [Give],
}

/// 一个 X 运行时实例（论文里的根 context 加编排器）。
///
/// 运行时可以在多个线程间共享（`Arc<Runtime>`）：
/// - 编排操作（插入、退役、替换、事务、推进）由一把可重入的编排锁串行化——
///   论文的生命周期规则是"一次一步"的交错语义，这里保持不变；
/// - 同一轮里可以执行的多个激活步骤（不同线的 L-Iter）分到多个线程并行执行：
///   Loading 中的线不提供任何 key，它们的效应按论文的独立性（Lemma 66）两两可交换，
///   所以并行执行等价于某个串行顺序；
/// - 工具调用、草稿提交、唤醒本来就可以来自任何线程。
pub struct Runtime {
    inner: Mutex<Inner>,
    orch: OrchLock,
    tools: Arc<ToolTable>,
    desk: Arc<Desk>,
    live_region_bytes: Arc<AtomicUsize>,
    shadow: ShadowDir,
    loader: LoaderKind,
    wakeups: Arc<Wakeups>,
    runtime_no: u32,
    next_token: AtomicU32,
    parallelism: AtomicUsize,
}

struct ActCtx {
    rt: *const Runtime,
    id: StrandId,
}

impl Runtime {
    /// 使用自研映射器的运行时。
    pub fn new() -> Result<Runtime, String> {
        Self::with_loader(LoaderKind::Mapped)
    }

    pub fn with_loader(loader: LoaderKind) -> Result<Runtime, String> {
        let tools = Arc::new(ToolTable::default());
        let wakeups = Arc::new(Wakeups::default());
        let runtime_no = wake::register(&wakeups);
        Ok(Runtime {
            wakeups,
            runtime_no,
            next_token: AtomicU32::new(1),
            parallelism: AtomicUsize::new(
                std::thread::available_parallelism().map_or(1, |n| n.get()),
            ),
            orch: OrchLock::default(),
            loader,
            inner: Mutex::new(Inner {
                strands: BTreeMap::new(),
                next_id: 1,
                events: Vec::new(),
                txns: Vec::new(),
            }),
            desk: Arc::new(Desk::new(tools.clone())),
            tools,
            live_region_bytes: Arc::new(AtomicUsize::new(0)),
            shadow: ShadowDir::new()?,
        })
    }

    /// 取运行时内部状态的锁。同一线程重入会立即 panic（而不是死锁）。
    fn st(&self) -> Locked<'_, Inner> {
        Locked::new(&self.inner)
    }

    // ---------- 编排操作（O-Insert / O-Retire / 热替换） ----------

    /// 织入一份线镜像（O-Insert），随后自动推进到静止态。
    pub fn weave(&self, src: &Path) -> Result<StrandId, String> {
        let _orch = self.orch.lock();
        let lib = self.open(src)?;
        let id = self.insert_lib(lib)?;
        self.settle();
        Ok(id)
    }

    fn open(&self, src: &Path) -> Result<Image, String> {
        match self.loader {
            LoaderKind::Mapped => Ok(Image::Mapped(MappedImage::load(src)?)),
            LoaderKind::System => {
                let staged = self.shadow.stage(src)?;
                Ok(Image::System(Library::open_strand(&staged)?))
            }
        }
    }

    pub fn loader(&self) -> LoaderKind {
        self.loader
    }

    fn insert_lib(&self, lib: Image) -> Result<StrandId, String> {
        let desc = lib.desc()?;
        let Header { name, needs, gives } = unsafe { read_header(&lib, desc)? };
        let mut inner = self.st();
        inner.admit(&name, &needs, &gives, None)?;
        let id = inner.next_id;
        inner.next_id += 1;
        inner.strands.insert(
            id,
            Strand {
                name: name.clone(),
                lib: Some(lib),
                desc,
                needs,
                gives,
                state: State::Inactive,
                committed: None,
                acc: Vec::new(),
                calls: Arc::default(),
                region: None,
                table: HashMap::new(),
                retired: false,
                faulted: None,
                frame: std::ptr::null_mut(),
                pending: false,
                token: 0,
            },
        );
        inner.events.push(Event::Inserted { id, name });
        Ok(id)
    }

    /// 退役（O-Retire），随后推进到静止态；退役线拆出后被移除，镜像解除映射。
    pub fn unweave(&self, id: StrandId) {
        let _orch = self.orch.lock();
        if let Some(f) = self.st().strands.get_mut(&id) {
            f.retired = true;
        }
        self.settle();
    }

    /// 整体拆出时同时标记所有线，防止可选依赖消失导致消费方在退出期间再次激活。
    pub fn unweave_all(&self) {
        let _orch = self.orch.lock();
        {
            let mut inner = self.st();
            // 终止尚未提交的换线，避免拆出过程中重新织入旧版本。
            inner.txns.clear();
            for strand in inner.strands.values_mut() {
                strand.retired = true;
            }
        }
        self.settle();
    }

    /// 事务式热替换：等价于只含一项 `Replace` 的 [`Runtime::transaction`]。
    pub fn reweave(&self, old: StrandId, src: &Path) -> Result<StrandId, String> {
        self.transaction(&[Change::Replace(old, src)])
            .map(|ids| ids[0])
            .map_err(|e| {
                e.replace("现有配置未受影响", "旧版本未受影响").replace(
                    "事务中有线未能激活，已整体回滚",
                    "新版本未能激活，已回滚到旧版本",
                )
            })
    }

    /// 多线原子变更：一组插入、替换、退役要么全部生效，要么全部不生效。
    ///
    /// 1. 先加载全部新镜像，按**最终配置**做装配期检查（提供不相交、接口兼容、无环）。
    ///    不通过就什么都不动——这是接口大改（提供方和消费方都升主版本）唯一可行的路径：
    ///    单独换哪一个都不兼容，一起换才兼容。
    /// 2. 退役被替换、被退役的线（按论文顺序拆除，消费方先走），保留它们的镜像；
    ///    插入全部新镜像，推进生命周期。
    /// 3. 新成员全部激活成功则提交，关闭旧镜像；任何一个失败（包括异步激活稍后失败）
    ///    就整体回滚：撤下全部新成员，把旧镜像重新插入。
    ///
    /// 返回新线的编号（按 `Insert` / `Replace` 出现的顺序）。新成员有异步激活尚未完成时也返回 `Ok`，
    /// 提交或回滚随后在 `settle` 中发生（见 [`Event::Committed`] / [`Event::RolledBack`]）。
    pub fn transaction(&self, changes: &[Change]) -> Result<Vec<StrandId>, String> {
        let _orch = self.orch.lock();
        // 1. 加载并预检。
        let mut new_libs: Vec<Image> = Vec::new();
        let mut headers: Vec<Header> = Vec::new();
        let mut removed: HashSet<StrandId> = HashSet::new();
        let fail = |libs: Vec<Image>, e: String| {
            for l in libs {
                l.close();
            }
            Err(e)
        };
        for c in changes {
            if let Change::Replace(old, _) | Change::Retire(old) = c {
                if !self.st().strands.contains_key(old) || !removed.insert(*old) {
                    return fail(new_libs, format!("线 {old} 不存在或在事务里出现了两次"));
                }
            }
            if let Change::Insert(src) | Change::Replace(_, src) = c {
                let lib = match self.open(src) {
                    Ok(l) => l,
                    Err(e) => return fail(new_libs, e),
                };
                let h = match lib.desc().and_then(|d| unsafe { read_header(&lib, d) }) {
                    Ok(h) => h,
                    Err(e) => {
                        lib.close();
                        return fail(new_libs, e);
                    }
                };
                new_libs.push(lib);
                headers.push(h);
            }
        }
        let nodes: Vec<Node> = headers
            .iter()
            .map(|h| Node {
                name: &h.name,
                needs: &h.needs,
                gives: &h.gives,
            })
            .collect();
        if let Err(e) = self.st().admit_set(&nodes, &removed) {
            return fail(new_libs, format!("{e}；现有配置未受影响"));
        }

        // 2. 退役旧的（镜像留作回滚用），插入新的。
        let mut fallbacks = Vec::new();
        {
            let mut inner = self.st();
            for id in &removed {
                let f = inner.strands.get_mut(id).unwrap();
                f.retired = true;
                if let Some(lib) = f.lib.take() {
                    fallbacks.push(lib);
                }
            }
        }
        self.settle();
        let mut members = Vec::new();
        for lib in new_libs {
            match self.insert_lib(lib) {
                Ok(id) => members.push(id),
                Err(e) => {
                    // 预检与插入之间配置可能改变。已插入的成员此时尚未激活。
                    self.st().events.push(Event::Log {
                        id: 0,
                        name: "x_runtime".into(),
                        msg: e,
                    });
                    break;
                }
            }
        }
        let incomplete = members.len() != headers.len();
        {
            let mut inner = self.st();
            if incomplete {
                for id in &members {
                    inner.strands.get_mut(id).unwrap().retired = true;
                }
            }
            inner.txns.push(Txn {
                members: members.clone(),
                fallbacks,
                rolling_back: incomplete,
            });
        }
        self.settle();

        // 回滚会移除新编号。事件可被其他线程取走，不能用它判定事务结果。
        let inner = self.st();
        if incomplete || members.iter().any(|id| !inner.strands.contains_key(id)) {
            Err("事务中有线未能激活，已整体回滚".into())
        } else {
            Ok(members)
        }
    }

    /// 在静止点处理事务：全部成员 Active 则提交；有成员失败（或依赖不满足而停在 Inactive）则回滚。
    /// 返回是否做了改动（需要继续推进）。
    fn resolve_txns(&self) -> bool {
        let mut inner = self.st();
        let mut changed = false;
        let mut i = 0;
        while i < inner.txns.len() {
            let t = &inner.txns[i];
            let state = |id: &StrandId| inner.strands.get(id).map(|f| f.state);
            if t.rolling_back {
                if t.members.iter().all(|m| state(m).is_none()) {
                    // 新成员都已拆完、移除：把旧镜像装回去。
                    let t = inner.txns.remove(i);
                    inner.events.push(Event::RolledBack { members: t.members });
                    drop(inner);
                    for lib in t.fallbacks {
                        let _ = self.insert_lib(lib);
                    }
                    return true;
                }
                i += 1;
                continue;
            }
            let all_active = t.members.iter().all(|m| state(m) == Some(State::Active));
            let any_loading = t.members.iter().any(|m| state(m) == Some(State::Loading));
            let failed = t
                .members
                .iter()
                .any(|m| matches!(state(m), None | Some(State::Failed)));
            if all_active {
                let t = inner.txns.remove(i);
                inner.events.push(Event::Committed { members: t.members });
                for lib in t.fallbacks {
                    lib.close();
                }
                changed = true;
            } else if any_loading && !failed {
                i += 1;
            } else {
                // 静止了却没有全部激活：失败、被拆、或依赖不满足。整体回滚。
                let members = t.members.clone();
                inner.txns[i].rolling_back = true;
                for m in &members {
                    if let Some(f) = inner.strands.get_mut(m) {
                        f.retired = true;
                    }
                }
                changed = true;
                i += 1;
            }
        }
        changed
    }

    // ---------- 生命周期推进 ----------

    /// 反复应用生命周期规则，直到静止（论文定理 73 保证无环时一定会停下）。
    pub fn settle(&self) {
        let _orch = self.orch.lock();
        loop {
            for (owner, fault) in self.tools.take_faults() {
                self.blame(&fault, Some(owner));
            }
            self.take_wakeups();
            let step = self.st().next_step();
            match step {
                None => {
                    if self.resolve_txns() {
                        continue;
                    }
                    return;
                }
                Some(Step::Leave(id)) => {
                    let mut inner = self.st();
                    let name = inner.name(id);
                    let f = inner.strands.get_mut(&id).unwrap();
                    f.calls.close();
                    f.state = State::Unloading;
                    inner.events.push(Event::Leave { id, name });
                }
                Some(Step::Divert(id)) => {
                    // L-Divert：激活到一半依赖变了。不再继续迭代（帧里的续体作废），
                    // 带着已累积的逆操作进入 Unloading，由 L-Unload 撤销。
                    let mut inner = self.st();
                    let f = inner.strands.get_mut(&id).unwrap();
                    f.state = State::Unloading;
                    f.pending = false;
                    f.token = 0;
                    let name = f.name.clone();
                    inner.events.push(Event::Diverted { id, name });
                }
                Some(Step::Iter(ids)) => self.iter_batch(&ids),
                Some(Step::Unload(id)) => {
                    let n = self.run_inverses(id);
                    let mut inner = self.st();
                    let f = inner.strands.get_mut(&id).unwrap();
                    f.region = None;
                    f.frame = std::ptr::null_mut();
                    f.committed = None;
                    f.table.clear();
                    let failed = f.faulted.take().is_some();
                    f.state = if failed {
                        State::Failed
                    } else {
                        State::Inactive
                    };
                    let name = f.name.clone();
                    inner.events.push(Event::Deactivated {
                        id,
                        name: name.clone(),
                        inverses: n,
                    });
                    if failed {
                        inner.events.push(Event::Failed {
                            id,
                            name,
                            code: ERR_FAULT,
                        });
                    }
                }
                Some(Step::Begin(id, view)) => self.begin(id, view),
                Some(Step::Remove(id)) => {
                    let mut inner = self.st();
                    let f = inner.strands.remove(&id).unwrap();
                    let unmapped = f.lib.map(|lib| lib.close());
                    inner.events.push(Event::Removed {
                        id,
                        name: f.name,
                        unmapped,
                    });
                }
            }
        }
    }

    /// 按 LIFO 执行累加器里的逆操作。执行期间不持有借用：逆操作可能调用别的线。
    fn run_inverses(&self, id: StrandId) -> usize {
        // 逆操作可能比工具更晚登记。执行第一条逆操作前就要等在途调用结束。
        let calls = self.st().strands[&id].calls.clone();
        calls.close();
        calls.wait_idle();
        let acc = std::mem::take(&mut self.st().strands.get_mut(&id).unwrap().acc);
        let mut n = 0;
        for inv in acc.into_iter().rev() {
            n += 1;
            match inv {
                Inverse::Host(effects) => {
                    n += effects.len() - 1;
                    drop(effects);
                }
                Inverse::Withdraw(key) => {
                    self.st().strands.get_mut(&id).unwrap().table.remove(&key);
                }
                Inverse::Tool(name) => self.tools.remove(&name),
                Inverse::Custom { f, data } => {
                    if let Err(fault) = guard::call(|| f(data)) {
                        self.blame(&fault, Some(id));
                    }
                }
            }
        }
        n
    }

    /// 把积压的唤醒令牌分给对应的、正在等待的激活。过期令牌直接丢弃。
    fn take_wakeups(&self) {
        let tokens = self.wakeups.drain();
        if tokens.is_empty() {
            return;
        }
        let mut inner = self.st();
        for f in inner.strands.values_mut() {
            if f.state == State::Loading && f.token != 0 && tokens.contains(&f.token) {
                f.pending = false;
            }
        }
    }

    /// L-Begin：进入 Loading，提交视图，分配内存区和激活帧。第一步由 L-Iter 执行。
    fn begin(&self, id: StrandId, view: BTreeMap<String, StrandId>) {
        let seq = self.next_token.fetch_add(1, Ordering::Relaxed).max(1);
        let mut inner = self.st();
        let live = self.live_region_bytes.clone();
        let f = inner.strands.get_mut(&id).unwrap();
        f.state = State::Loading;
        f.calls = Arc::default();
        f.committed = Some(view);
        f.table.clear();
        f.pending = false;
        f.token = wake::token(self.runtime_no, seq);
        let mut region = Region::new(live);
        let (size, align) = unsafe { ((*f.desc).frame_size, (*f.desc).frame_align.max(1)) };
        f.frame = if size == 0 {
            std::ptr::null_mut()
        } else {
            let p = region.alloc(size, align);
            if !p.is_null() {
                unsafe { std::ptr::write_bytes(p, 0, size) };
            }
            p
        };
        f.region = Some(region);
        let name = f.name.clone();
        inner.events.push(Event::Begin { id, name });
        if size != 0 && inner.strands[&id].frame.is_null() {
            drop(inner);
            self.fail_activation(id, x_abi::ERR_OOM, None);
        }
    }

    /// L-Iter / L-Finish：执行激活的一步。
    /// 并行执行一批 L-Iter：线代码在各自的线程上跑，结果回到编排线程按线编号顺序落地。
    fn iter_batch(&self, ids: &[StrandId]) {
        let results: Vec<(i32, Option<StrandId>)> = if ids.len() == 1 || self.workers() <= 1 {
            ids.iter().map(|id| self.run_step(*id)).collect()
        } else {
            let chunk = ids.len().div_ceil(self.workers());
            std::thread::scope(|sc| {
                let handles: Vec<_> = ids
                    .chunks(chunk)
                    .map(|part| {
                        sc.spawn(move || {
                            part.iter().map(|id| self.run_step(*id)).collect::<Vec<_>>()
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .flat_map(|h| h.join().expect("激活工作线程异常退出"))
                    .collect()
            })
        };
        for (id, (rc, culprit)) in ids.iter().zip(results) {
            self.finish_step(*id, rc, culprit);
        }
    }

    fn workers(&self) -> usize {
        self.parallelism.load(Ordering::Relaxed).max(1)
    }

    /// 设置并行激活用的最多线程数（默认为 CPU 逻辑核数；1 表示全部在编排线程上串行执行）。
    pub fn set_parallelism(&self, n: usize) {
        self.parallelism.store(n.max(1), Ordering::Relaxed);
    }

    /// 执行一步激活（可在任何线程上调用）；返回返回码与故障的肇事线。
    fn run_step(&self, id: StrandId) -> (i32, Option<StrandId>) {
        let (desc, frame) = {
            let inner = self.st();
            let f = &inner.strands[&id];
            (f.desc, f.frame)
        };
        let mut actx = ActCtx {
            rt: self as *const Runtime,
            id,
        };
        let api = HostApi {
            ctx: &mut actx as *mut ActCtx as *mut c_void,
            get: host_get,
            provide: host_provide,
            alloc: host_alloc,
            effect: host_effect,
            tool: host_tool,
            log: host_log,
            offer: host_offer,
            waker: host_waker,
            wake: wake::wake,
        };
        let activate = unsafe { (*desc).activate };
        let prev = CURRENT_ACT.with(|c| c.replace(api.ctx as usize));
        let r = guard::call(|| activate(&api, frame));
        CURRENT_ACT.with(|c| c.set(prev));
        match r {
            Ok(rc) => (rc, None),
            Err(fault) => (ERR_FAULT, self.blame(&fault, Some(id))),
        }
    }

    /// 把一步激活的结果落地（L-Iter / L-Finish / 失败）。
    fn finish_step(&self, id: StrandId, rc: i32, culprit: Option<StrandId>) {
        let mut inner = self.st();
        let f = inner.strands.get_mut(&id).unwrap();
        let name = f.name.clone();
        // 这一步里线把坏参数交给了宿主（已记违规并标记故障）：不管它返回什么，都按失败处理。
        let rc = if rc >= 0 && f.faulted.is_some() {
            ERR_BAD_POINTER
        } else {
            rc
        };
        match rc {
            DONE => {
                f.state = State::Active;
                f.calls.publish();
                f.token = 0;
                inner.events.push(Event::Activated { id, name });
            }
            YIELD => inner.events.push(Event::Iter { id, name }),
            PENDING => {
                // 先置 pending，唤醒在下一轮 settle 开头才处理，所以不会丢唤醒。
                f.pending = true;
                inner.events.push(Event::Pending { id, name });
            }
            _ => {
                drop(inner);
                self.fail_activation(id, rc, culprit);
            }
        }
    }

    /// 激活失败（论文 4.4 节 Failure）：撤销已做的每一步，进入 Failed；
    /// 如果这是热替换的新版本，把旧版本装回去。
    fn fail_activation(&self, id: StrandId, rc: i32, culprit: Option<StrandId>) {
        self.run_inverses(id);
        {
            let mut inner = self.st();
            let f = inner.strands.get_mut(&id).unwrap();
            f.region = None;
            f.frame = std::ptr::null_mut();
            f.committed = None;
            f.table.clear();
            f.pending = false;
            f.token = 0;
            // 故障出在别的线（比如激活时调用的提供方）：本线没有故障，回到 Inactive，
            // 等那个提供方被拆掉、换上新的之后再激活。
            let self_faulted = f.faulted.take().is_some();
            let innocent = culprit.is_some_and(|c| c != id) && !self_faulted;
            f.state = if innocent {
                State::Inactive
            } else {
                State::Failed
            };
            let name = f.name.clone();
            inner.events.push(Event::Failed { id, name, code: rc });
        }
    }

    /// 编排线程等待唤醒：反复推进生命周期，直到 `done` 成立或超时。返回 `done` 是否成立。
    pub fn run_until(&self, timeout: Duration, done: impl Fn(&Runtime) -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            self.settle();
            if done(self) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            self.wakeups.wait(deadline - now);
        }
    }

    /// 是否还有激活在等唤醒。
    pub fn has_pending(&self) -> bool {
        self.st()
            .strands
            .values()
            .any(|f| f.state == State::Loading && f.pending)
    }

    // ---------- 查询 ----------

    pub fn state(&self, id: StrandId) -> Option<State> {
        self.st().strands.get(&id).map(|f| f.state)
    }

    /// 线头部的依赖与提供，连同接口和指纹，例如
    /// `need counter: x.Counter@1/4 #…`。
    pub fn ports(&self, id: StrandId) -> Vec<String> {
        let inner = self.st();
        let Some(f) = inner.strands.get(&id) else {
            return Vec::new();
        };
        let needs = f.needs.iter().map(|n| {
            format!(
                "need {}{}: {}",
                n.key,
                if n.optional { "?" } else { "" },
                n.iface
            )
        });
        let gives = f
            .gives
            .iter()
            .map(|g| format!("give {}: {}", g.key, g.iface));
        needs.chain(gives).collect()
    }

    pub fn strand_count(&self) -> usize {
        self.st().strands.len()
    }

    pub fn events(&self) -> Vec<Event> {
        self.st().events.clone()
    }

    /// 一次取走自上次读取以来的全部事件，不复制字符串。
    pub fn take_events(&self) -> Vec<Event> {
        std::mem::take(&mut self.st().events)
    }

    pub fn clear_events(&self) {
        self.st().events.clear();
    }

    /// 在当前激活的调用队列内执行宿主操作。外层错误表示未能进入队列。
    /// 内层失败在返回前撤销，成功的效应保留到本次激活结束。
    /// 回调内不能编排、拆出或同步调用本线。通过工具表调用其他线时也要避免调用环。
    pub fn execute<T, E>(
        &self,
        id: StrandId,
        body: impl FnOnce(&mut Effects) -> Result<T, E>,
    ) -> Result<Result<T, E>, QueueError> {
        let calls = {
            let inner = self.st();
            inner
                .strands
                .get(&id)
                .filter(|strand| strand.state == State::Active)
                .ok_or(QueueError::Unavailable)?
                .calls
                .clone()
        };
        let _turn = calls.enter()?;
        let mut effects = Effects::default();
        let result = body(&mut effects);
        if result.is_ok() && !effects.is_empty() {
            // 拆出必须等到本次执行权释放，因此这里仍是同一代激活。
            self.st()
                .strands
                .get_mut(&id)
                .unwrap()
                .acc
                .push(Inverse::Host(effects));
        }
        Ok(result)
    }

    /// 工具表可以克隆给其他线程并发调用。
    pub fn tools(&self) -> Arc<ToolTable> {
        self.tools.clone()
    }

    pub fn call_tool(&self, name: &str, arg: i64) -> Option<i64> {
        self.try_call_tool(name, arg).ok()
    }

    /// 在编排线程上调用工具；出故障时立即推进生命周期，把出错的线拆掉。
    pub fn try_call_tool(&self, name: &str, arg: i64) -> Result<i64, CallError> {
        let r = self.tools.try_call(name, arg);
        if matches!(r, Err(CallError::Fault(_))) {
            self.settle();
        }
        r
    }

    /// 给模型看的工具目录快照：每项带登记代际号和提供它的线名。
    pub fn catalog(&self) -> Catalog {
        let inner = self.st();
        let tools = self
            .tools
            .snapshot()
            .into_iter()
            .map(|t| {
                let strand = inner
                    .strands
                    .get(&t.owner)
                    .map(|f| f.name.clone())
                    .unwrap_or_default();
                (t, strand)
            })
            .collect();
        Catalog { tools }
    }

    /// 按快照句柄调用（Agent 的正规路径）：代码或依赖在快照之后变过就返回 `Stale`。
    pub fn call(&self, tool: &ToolRef, arg: i64) -> Result<i64, CallError> {
        let r = self.tools.call_ref(tool, arg);
        if matches!(r, Err(CallError::Fault(_))) {
            self.settle();
        }
        r
    }

    // ---------- 草稿、许可与提交 ----------

    /// 草稿台可以克隆给其他线程使用。
    pub fn desk(&self) -> Arc<Desk> {
        self.desk.clone()
    }

    /// 按快照句柄出一份草稿（没有对外效应）。
    pub fn preview(&self, tool: &ToolRef, arg: i64) -> Result<Preview, CallError> {
        let r = self.desk.preview(tool, arg);
        if matches!(r, Err(CallError::Fault(_))) {
            self.settle();
        }
        r
    }

    /// 用户或策略看过草稿后签发一次性许可。
    pub fn permit(&self, preview: &Preview) -> Result<Permit, CommitError> {
        self.desk.permit(preview)
    }

    /// 凭许可提交草稿；返回目标的新修订号。
    pub fn commit(&self, preview: &Preview, permit: Permit) -> Result<i64, CommitError> {
        let r = self.desk.commit(preview, permit);
        if matches!(r, Err(CommitError::Fault(_))) {
            self.settle();
        }
        r
    }

    pub fn discard(&self, preview: &Preview) {
        self.desk.discard(preview)
    }

    /// 把故障归到出错指令所在的线（找不到就归 `fallback`），标记它待拆除。
    fn blame(&self, fault: &Fault, fallback: Option<StrandId>) -> Option<StrandId> {
        let mut inner = self.st();
        let culprit = inner
            .strands
            .iter()
            .find(|(_, f)| f.lib.as_ref().is_some_and(|l| l.contains(fault.rip)))
            .map(|(id, _)| *id)
            .or(fallback)
            .filter(|id| inner.strands.contains_key(id))?;
        let f = inner.strands.get_mut(&culprit).unwrap();
        let base = f.lib.as_ref().map_or(0, |l| l.base());
        let detail = format!(
            "{}；出错指令位于 {}+{:#x}",
            fault.describe(),
            f.name,
            fault.rip.wrapping_sub(base)
        );
        if f.faulted.is_none() {
            f.faulted = Some(detail.clone());
        }
        if f.state == State::Inactive {
            f.state = State::Failed;
            f.faulted = None;
        }
        let name = f.name.clone();
        inner.events.push(Event::Fault {
            id: culprit,
            name,
            detail,
        });
        Some(culprit)
    }

    /// 所有线内存区当前占用的字节数；全部拆出后应为 0。
    pub fn live_region_bytes(&self) -> usize {
        self.live_region_bytes.load(Ordering::Relaxed)
    }

    pub fn shadow_dir(&self) -> &Path {
        self.shadow.path()
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        wake::unregister(self.runtime_no);
        self.unweave_all();
    }
}

// ---------- HostApi 回调：线经这里与运行时交互 ----------

struct Header {
    name: String,
    needs: Vec<Need>,
    gives: Vec<Give>,
}

/// 读取线头部（名字、依赖规格 R、提供 P），并把接口描述复制出镜像。
unsafe fn read_header(lib: &Image, desc: *const StrandDesc) -> Result<Header, String> {
    let d = &*desc;
    let name = lib.text(d.name)?;
    if d.frame_size != 0 && (!d.frame_align.is_power_of_two() || d.frame_align > 4096) {
        return Err(format!("线 {name} 的激活帧对齐无效"));
    }
    let port = |p: &Port| -> Result<(String, IfaceInfo), String> {
        let key = lib.text(p.key)?;
        let info =
            IfaceInfo::read(lib, p.iface).map_err(|e| format!("线 {name} 的 `{key}`：{e}"))?;
        Ok((key, info))
    };
    let mut needs = Vec::new();
    let mut keys = HashSet::new();
    for p in lib.table(d.needs, d.needs_len)? {
        let (key, iface) = port(p)?;
        let base = key.strip_suffix('?').unwrap_or(&key);
        if base.is_empty() || !keys.insert(base.to_owned()) {
            return Err(format!("线 {name} 的依赖键为空或重复：`{key}`"));
        }
        needs.push(match key.strip_suffix('?') {
            Some(k) => Need {
                key: k.to_string(),
                optional: true,
                iface,
            },
            None => Need {
                key,
                optional: false,
                iface,
            },
        });
    }
    let mut gives = Vec::new();
    keys.clear();
    for p in lib.table(d.gives, d.gives_len)? {
        let (key, iface) = port(p)?;
        if key.is_empty() || !keys.insert(key.clone()) {
            return Err(format!("线 {name} 的提供键为空或重复：`{key}`"));
        }
        gives.push(Give { key, iface });
    }
    Ok(Header { name, needs, gives })
}

thread_local! {
    /// 本线程上正在执行的那一步激活的 ctx；宿主回调只认它。
    static CURRENT_ACT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 宿主回调的公共入口。线能让宿主代码出错的途径就是这些回调，所以入口处：
/// - 检查剩余栈，不够就拒绝（回调体内因此不会栈溢出）；
/// - 只认本线程上正在执行的那一步激活的 ctx——伪造的 ctx、激活结束后还留着 HostApi
///   在工具里调用、在别的线程上调用，都被拒绝，而不是去解引用一个野指针。
fn enter<'a>(ctx: *mut c_void) -> Result<(&'a Runtime, StrandId, guard::HostScope), i32> {
    let Some(scope) = guard::enter_host() else {
        return Err(ERR_STACK);
    };
    if ctx.is_null() || CURRENT_ACT.with(|c| c.get()) != ctx as usize {
        return Err(ERR_BAD_CTX);
    }
    let a = unsafe { &*(ctx as *const ActCtx) };
    Ok((unsafe { &*a.rt }, a.id, scope))
}

/// 线违规：记一条事件；`fatal` 时标记它出故障，激活结束后按正常顺序拆除、进入 Failed。
fn violation(rt: &Runtime, id: StrandId, key: &str, code: i32) -> i32 {
    let mut inner = rt.st();
    let name = inner.name(id);
    let fatal = matches!(code, ERR_BAD_POINTER | ERR_STACK);
    if let Some(f) = inner.strands.get_mut(&id) {
        if fatal && f.faulted.is_none() {
            f.faulted = Some(format!("宿主回调收到无效参数：{key}"));
        }
    }
    inner.events.push(Event::Violation {
        id,
        name,
        key: key.to_string(),
        code,
    });
    code
}

/// 安全地读线交来的字符串。
fn read_str(s: XStr, max: usize) -> Option<String> {
    if s.len > max {
        return None;
    }
    String::from_utf8(guard::copy_in(s.ptr as usize, s.len)?).ok()
}

/// 代码指针必须落在线自己的镜像里——否则宿主日后调用它时，出错的指令不在任何线里，拦不住。
fn owns_code(rt: &Runtime, id: StrandId, addr: usize) -> bool {
    rt.st()
        .strands
        .get(&id)
        .and_then(|f| f.lib.as_ref())
        .is_some_and(|l| l.owns_code(addr))
}

const MAX_KEY: usize = 4096;

extern "C" fn host_get(
    ctx: *mut c_void,
    key: XStr,
    want: *const IfaceDesc,
    out: *mut *const c_void,
) -> i32 {
    let (rt, id, _s) = match enter(ctx) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let Some(key) = read_str(key, MAX_KEY) else {
        return violation(rt, id, "get: key 指针无效", ERR_BAD_POINTER);
    };
    let Some(want) = iface::probe_chain(want) else {
        return violation(rt, id, "get: 接口描述指针无效", ERR_BAD_POINTER);
    };
    let found = {
        let inner = rt.st();
        let f = &inner.strands[&id];
        match f.needs.iter().find(|n| n.key == key) {
            None => None,
            // 按什么接口去读，必须是头部声明接口的前缀（可以只读前几个字段）。
            Some(n) if !iface::is_prefix_of(&want, &n.iface) => Some(Err(())),
            Some(_) => Some(Ok(f
                .committed
                .as_ref()
                .and_then(|c| c.get(&key))
                .and_then(|p| inner.strands.get(p))
                .and_then(|pf| pf.table.get(&key).copied()))),
        }
    };
    match found {
        None => violation(rt, id, &key, ERR_UNDECLARED),
        Some(Err(())) => violation(rt, id, &key, ERR_IFACE),
        Some(Ok(None)) => ERR_UNAVAILABLE,
        Some(Ok(Some(v))) => {
            // ABI 约定 out 是本次调用的独占输出槽，探针处理不可写地址。
            if unsafe { guard::write_out(out, v) } {
                OK
            } else {
                violation(rt, id, "get: out 指针无效", ERR_BAD_POINTER)
            }
        }
    }
}

extern "C" fn host_provide(
    ctx: *mut c_void,
    key: XStr,
    iface: *const IfaceDesc,
    value: *const c_void,
) -> i32 {
    let (rt, id, _s) = match enter(ctx) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let Some(key) = read_str(key, MAX_KEY) else {
        return violation(rt, id, "provide: key 指针无效", ERR_BAD_POINTER);
    };
    let Some(actual) = iface::probe_chain(iface) else {
        return violation(rt, id, "provide: 接口描述指针无效", ERR_BAD_POINTER);
    };
    let code = {
        let mut inner = rt.st();
        let f = inner.strands.get_mut(&id).unwrap();
        match f.gives.iter().find(|g| g.key == key) {
            None => ERR_NOT_GIVEN,
            Some(g) if !iface::extends(&actual, &g.iface) => ERR_IFACE,
            Some(_) if f.table.contains_key(&key) => ERR_DUPLICATE,
            Some(_) if value.is_null() => ERR_BAD_POINTER,
            Some(_) => {
                f.table.insert(key.clone(), value);
                f.acc.push(Inverse::Withdraw(key.clone()));
                OK
            }
        }
    };
    if matches!(code, ERR_NOT_GIVEN | ERR_IFACE | ERR_BAD_POINTER) {
        violation(rt, id, &key, code)
    } else {
        code
    }
}

extern "C" fn host_alloc(ctx: *mut c_void, size: usize, align: usize) -> *mut u8 {
    let Ok((rt, id, _s)) = enter(ctx) else {
        return std::ptr::null_mut();
    };
    let mut inner = rt.st();
    match inner.strands.get_mut(&id).and_then(|f| f.region.as_mut()) {
        Some(r) => r.alloc(size, align),
        None => std::ptr::null_mut(),
    }
}

extern "C" fn host_effect(ctx: *mut c_void, inverse: InverseFn, data: *mut c_void) {
    let Ok((rt, id, _s)) = enter(ctx) else { return };
    if !owns_code(rt, id, inverse as usize) {
        violation(rt, id, "effect: 逆操作不在线镜像里", ERR_BAD_POINTER);
        return;
    }
    rt.st()
        .strands
        .get_mut(&id)
        .unwrap()
        .acc
        .push(Inverse::Custom { f: inverse, data });
}

extern "C" fn host_tool(ctx: *mut c_void, name: XStr, f: ToolFn, data: *mut c_void) -> i32 {
    let (rt, id, _s) = match enter(ctx) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let Some(name) = read_str(name, MAX_KEY) else {
        return violation(rt, id, "tool: 名字指针无效", ERR_BAD_POINTER);
    };
    if !owns_code(rt, id, f as usize) {
        return violation(rt, id, "tool: 工具函数不在线镜像里", ERR_BAD_POINTER);
    }
    let calls = rt.st().strands[&id].calls.clone();
    if !rt.tools.insert(&name, f, data, id, calls) {
        return ERR_DUPLICATE;
    }
    rt.st()
        .strands
        .get_mut(&id)
        .unwrap()
        .acc
        .push(Inverse::Tool(name));
    OK
}

extern "C" fn host_offer(
    ctx: *mut c_void,
    name: XStr,
    draft: DraftFn,
    apply: ApplyFn,
    data: *mut c_void,
) -> i32 {
    let (rt, id, _s) = match enter(ctx) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let Some(name) = read_str(name, MAX_KEY) else {
        return violation(rt, id, "offer: 名字指针无效", ERR_BAD_POINTER);
    };
    if !owns_code(rt, id, draft as usize) || !owns_code(rt, id, apply as usize) {
        return violation(rt, id, "offer: 函数不在线镜像里", ERR_BAD_POINTER);
    }
    let calls = rt.st().strands[&id].calls.clone();
    if !rt.tools.insert_offer(&name, draft, apply, data, id, calls) {
        return ERR_DUPLICATE;
    }
    rt.st()
        .strands
        .get_mut(&id)
        .unwrap()
        .acc
        .push(Inverse::Tool(name));
    OK
}

extern "C" fn host_waker(ctx: *mut c_void) -> u64 {
    let Ok((rt, id, _s)) = enter(ctx) else {
        return 0;
    };
    rt.st().strands.get(&id).map_or(0, |f| f.token)
}

extern "C" fn host_log(ctx: *mut c_void, msg: XStr) {
    let Ok((rt, id, _s)) = enter(ctx) else { return };
    let Some(msg) = read_str(msg, 64 * 1024) else {
        violation(rt, id, "log: 消息指针无效", ERR_BAD_POINTER);
        return;
    };
    let mut inner = rt.st();
    let name = inner.name(id);
    inner.events.push(Event::Log { id, name, msg });
}

/// 模型做决定时看到的工具目录。
#[derive(Debug, Clone)]
pub struct Catalog {
    /// (句柄, 提供该工具的线名)
    pub tools: Vec<(ToolRef, String)>,
}

impl Catalog {
    pub fn get(&self, name: &str) -> Option<&ToolRef> {
        self.tools
            .iter()
            .find(|(t, _)| t.name == name)
            .map(|(t, _)| t)
    }
}
