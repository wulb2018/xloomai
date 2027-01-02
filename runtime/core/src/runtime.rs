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

pub mod callbacks;
mod images;
pub(crate) mod manage;
pub(crate) mod membrane;
mod observation;
mod plugins;
mod resources;
mod scopes;
mod swap;
pub(crate) mod v5;
mod versions;
mod walks;

pub use observation::{ConnectionCounts, GrantCounts, ResourceSnapshot};

use crate::desk::{CommitError, Desk, Permit, Preview};
use crate::guard::{self, Fault};
use crate::meter::Meter;
use crate::iface::{self, IfaceInfo};
use crate::loader::{Image, Library, LoaderKind, ShadowDir};
use crate::mapper::MappedImage;
use crate::region::Region;
use crate::sync::{Locked, OrchLock};
use crate::tools::{CallError, ToolRef, ToolTable};
use crate::wake::{self, Wakeups};
use crate::{Context, Owner, Plan};
use images::{Doc, Images, Reject};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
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
    Drift {
        id: StrandId,
        field: String,
    },
    During {
        id: StrandId,
        path: Vec<String>,
        entered: bool,
    },
    Fired {
        id: StrandId,
        sequence: u64,
    },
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
    /// 请求要用的 key 不能用，请求没有发出。应用只知道是哪个 key，原因只在这里。
    KeyRefused {
        id: StrandId,
        name: String,
        key: String,
        reason: String,
    },
    /// 数据没能存盘。线照常运行，过一会儿再试，原因变了才再报告。
    Unsaved {
        name: String,
        reason: String,
    },
    /// 线代码出故障（panic / 硬件异常）。`name` 是出错指令所在的线。
    Fault {
        id: StrandId,
        name: String,
        /// 知道位置时开头是 `文件:行号：`。
        detail: String,
        at: Option<v5::Place>,
    },
    /// 线换掉自己的结果。`old` 是发起请求的编号，`id` 是现在的编号。
    /// `error` 为空表示已经换成新版本，否则是退回旧版本的原因。
    Rewoven {
        old: StrandId,
        id: StrandId,
        name: String,
        error: Option<String>,
    },
    /// 启动时有上次换上的版本。`error` 为空表示已经用上，否则是没有用上的原因，
    /// 这时 `failed` 是试过但没有激活的那根线，`id` 用的是启动参数给的镜像。
    Resumed {
        id: StrandId,
        name: String,
        image: String,
        failed: Option<StrandId>,
        error: Option<String>,
    },
    /// 启动时照版本记录装回上次插入的线（[`Runtime::weave_inserted`]）。没有装回来时 `id` 为空，`error` 是原因。
    Reinserted {
        id: Option<StrandId>,
        /// 当初插入它的线。
        owner: String,
        name: String,
        image: String,
        error: Option<String>,
    },
    /// 主控线替换、插入、拆出别的线的结果。没有做成时 `error` 是原因。
    Replaced {
        upgrade: manage::Upgrade,
        error: Option<String>,
    },
    /// 事务提交时报告实际解除映射的结果。None 仅表示回滚时重新使用旧镜像。
    Removed {
        id: StrandId,
        name: String,
        unmapped: Option<bool>,
    },
}

enum Inverse {
    Host {
        scope: Option<usize>,
        effects: Effects,
    },
    Withdraw(String),
    Tool(String),
    Custom {
        f: InverseFn,
        data: *mut c_void,
    },
}

#[derive(Clone)]
struct Need {
    key: String,
    optional: bool,
    iface: IfaceInfo,
}

#[derive(Clone)]
struct Give {
    key: String,
    iface: IfaceInfo,
}

struct Strand {
    callbacks: callbacks::Registrations,
    exports: v5::remote::Exports,
    keeps: v5::keep::Handoff,
    /// 数据可以存盘。新版本要等换线提交以后。
    lasting: bool,
    lineage: swap::Lineage,
    swap: swap::Slot,
    /// 最近一次激活失败的原因。
    cause: Option<String>,
    /// 因为接不上存过的数据而没能激活。
    misfit: bool,
    native: Option<v5::Instance>,
    plan: Arc<Plan>,
    memory: Arc<Mutex<Owner>>,
    bindings: BTreeMap<usize, Vec<StrandId>>,
    running: Option<scopes::Running>,
    quiet: BTreeMap<u64, x_execution::Deferred>,
    /// 要换掉自己，正在等遍历它的线做完。
    leaving: Option<walks::Departing>,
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
    /// 最近一次断线的原因和位置，只有知道位置时才有。
    broke: Option<(String, v5::Place)>,
    /// 分步激活的帧（在本线内存区里，随内存区回收）。
    frame: *mut u8,
    /// Loading 中、在等唤醒。
    pending: bool,
    /// 本次激活的唤醒令牌（0 表示没有进行中的激活）。
    token: u64,
}

impl Strand {
    /// 调用时能停下来等，由宿主做的事都要这样。
    fn waits(&self) -> bool {
        self.plan.waits()
    }
}

// 线里的裸指针指向线镜像与内存区，归运行时独占管理；跨线程访问都在 Inner 的锁之下。
unsafe impl Send for Strand {}

struct Inner {
    net_allow: Vec<String>,
    outbound: Arc<v5::net::Outbound>,
    keys: v5::net::Policy,
    projects: v5::project::Projects,
    allowed: v5::allowed::Allowed,
    session_slots: Arc<tokio::sync::Semaphore>,
    /// 见 [`Runtime::set_weave_patience`]。
    patience: Option<Duration>,
    /// 线可以从这些目录换掉自己，都已解析成真实路径。
    reweave_from: Vec<PathBuf>,
    manage: manage::Manager,
    versions: Option<versions::Versions>,
    walks: walks::Walks,
    /// 接口对不上、已经说过一次的，见 [`Inner::walk`]。
    mismatched: HashSet<(StrandId, StrandId)>,
    store: Option<Arc<v5::keep::Store>>,
    /// 换线过程中已经拆下旧版本、还没装上新版本的线。
    replacing: Vec<Moving>,
    /// 已换下、但宿主还拿着调用结果的旧镜像。
    leased: Vec<swap::Leased>,
    clock: x_execution::scheduler::Clock,
    strands: BTreeMap<StrandId, Strand>,
    next_id: StrandId,
    events: Vec<Event>,
    txns: Vec<Txn>,
    /// 影子目录随它删除，要等上面的镜像都释放，所以放在最后。
    images: Arc<Images>,
}

/// 正在停下的旧版本，这时表里和事务里都没有它。
struct Moving {
    /// 用过的编号。
    ids: swap::Former,
    name: String,
    gives: Vec<Give>,
}

/// 进行中的事务：新成员全部激活成功才提交（关闭旧镜像）；任何一个失败就整体回滚
/// （退役全部新成员，等它们拆完，再把旧镜像重新插入）。
struct Txn {
    members: Vec<StrandId>,
    fallbacks: BTreeMap<StrandId, Prepared>,
    rolling_back: bool,
    origin: manage::Origin,
    limits: manage::Limits,
    reason: Option<String>,
}

/// 描述符与所属的镜像一起移动。预检、安装和回滚复用同一次读取的表和 Plan。
struct Prepared {
    exports: v5::remote::Exports,
    keeps: v5::keep::Handoff,
    lineage: swap::Lineage,
    lib: Image,
    desc: *const StrandDesc,
    header: Header,
    plan: Arc<Plan>,
}

// 描述符指向同一个值持有的镜像。整个值只有一个主人，可以在线程间移交。
unsafe impl Send for Prepared {}

impl Prepared {
    fn node(&self) -> Node<'_> {
        self.header.node(&self.plan)
    }
}

/// 保留每项变更的新旧配对。插入和退役不占用另一端的下标。
struct Staged {
    old: Option<StrandId>,
    new: Option<Prepared>,
}

/// 线现在能不能用，见 [`Runtime::health`]。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    Active,
    /// 正在激活、停下或者换版本，过一会儿再看。
    Busy,
    /// 出了故障、没能激活或者缺少依赖，换上新版本或者补上依赖以前不会好。
    Down(String),
}

/// 见 [`Runtime::down_code`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownCode {
    /// 缺少依赖，补上以后就好。
    MissingDependency,
    /// 存过的数据和这个版本的 `keep` 接不上。
    SavedData,
}

/// 事务里的一项变更。
pub enum Change<'a> {
    Insert(&'a Path),
    InsertWith(&'a Path, &'a Plan),
    ReplaceWith(StrandId, &'a Path, &'a Plan),
    Replace(StrandId, &'a Path),
    Retire(StrandId),
}

enum Step {
    Enter(StrandId, usize, Vec<StrandId>),
    Exit(StrandId, usize),
    Resume(StrandId),
    Leave(StrandId),
    Unload(StrandId),
    Begin(StrandId, BTreeMap<String, StrandId>),
    Divert(StrandId),
    /// 本轮所有可以走一步的激活（可并行执行）。
    Iter(Vec<StrandId>),
    Remove(StrandId),
}

impl Strand {
    /// 调用成功后接管账本里延迟的动作和换线请求。
    fn settle_ledger(&mut self, effects: &mut Effects, wakeups: &Wakeups) {
        if !effects.has_deferred() {
            return;
        }
        while let Some((sequence, action)) = effects.pop_quiet() {
            self.quiet.insert(sequence, action);
        }
        for commit in effects.take_commits() {
            commit();
        }
        wakeups.notify();
    }
}

impl Inner {
    fn retire(&mut self, id: StrandId) {
        if let Some(f) = self.strands.get_mut(&id) {
            f.callbacks.close();
            f.retired = true;
            let (name, needs) = (f.name.clone(), f.needs.clone());
            self.forget_early(&name, &needs);
        }
    }

    /// 事务已有结果，关闭换下来的镜像，返回新成员。
    fn close_old(&mut self, txn: Txn) -> Vec<StrandId> {
        let old = txn.fallbacks.into_iter();
        self.leased.extend(old.map(|(id, old)| swap::Leased {
            id,
            name: old.header.name,
            lib: old.lib,
            lease: old.lineage.lease,
        }));
        self.close_released(false);
        txn.members
    }

    /// 这根线的织入体、条件块一直在计算时，编排最多等多久。没有就一直等。
    fn patience(&self, id: StrandId) -> Option<Duration> {
        let mut txns = self.txns.iter();
        let timed = txns.any(|t| t.limits.timed() && t.members.contains(&id));
        self.patience.or(timed.then_some(Duration::from_secs(1)))
    }

    /// key 当前由哪个 Active 线提供（论文：只有 Active 线的绑定才算数）。
    fn provider_of(&self, key: &str, except: StrandId) -> Option<StrandId> {
        self.strands
            .iter()
            .find(|(id, f)| **id != except && f.state == State::Active && f.table.contains_key(key))
            .map(|(id, _)| *id)
    }

    /// 线 `id` 的依赖键现在由谁提供。膜的键只在本线内有效，和别的线提供的同名键无关。
    fn resolve(&self, id: StrandId, key: &str) -> Option<StrandId> {
        match self.strands[&id].plan.membrane(key) {
            Some(port) => port.present(),
            None => self.provider_of(key, id).or_else(|| {
                let mut needs = self.strands[&id].needs.iter();
                let need = needs.find(|n| n.key == key)?;
                self.offers(id, need)
            }),
        }
    }

    /// 宿主只在没有别的线提供时才提供。那根线还没激活时，等它。
    fn vacant(&self, id: StrandId, need: &Need) -> bool {
        let gives = |s: &Strand| !s.retired && s.gives.iter().any(|g| g.key == need.key);
        !self
            .strands
            .iter()
            .any(|(other, s)| *other != id && gives(s))
    }
    /// 由宿主自己的网络客户端提供。
    fn serves_net(&self, id: StrandId, need: &Need) -> bool {
        self.nets(self.strands[&id].waits(), need) && self.vacant(id, need)
    }
    fn nets(&self, waits: bool, need: &Need) -> bool {
        waits && x_xir::is_net_client(&need.iface.name) && !self.clock.is_virtual()
    }
    /// 放行给这根线的项目或者文件夹。
    fn offers(&self, id: StrandId, need: &Need) -> Option<StrandId> {
        let f = &self.strands[&id];
        let given = self.given(&f.name, f.waits(), need);
        given.filter(|_| self.vacant(id, need))
    }
    fn given(&self, name: &str, waits: bool, need: &Need) -> Option<StrandId> {
        if self.projects.serves(name, need) {
            Some(membrane::HOST)
        } else {
            self.allowed.serves(name, need).filter(|_| waits)
        }
    }
    /// 没有别的线提供时，宿主会不会向这根线提供这个依赖。线可以还没有织入。
    fn hosted(&self, name: &str, waits: bool, need: &Need) -> bool {
        self.nets(waits, need)
            || self.given(name, waits, need).is_some()
            || waits && self.allowed.basic(&need.iface)
    }

    /// 目标视图（定义 53）：退役或依赖不满足时为 None。
    fn target(&self, id: StrandId) -> Option<BTreeMap<String, StrandId>> {
        let f = &self.strands[&id];
        if f.retired || f.state == State::Failed || f.faulted.is_some() {
            return None;
        }
        let mut view = BTreeMap::new();
        // 由 during 管理的可选端口不交给主织入体，避免它持有过期的裸指针。
        // X 线只能在 during 里用可选依赖，没有对应的 during 时就是没有用到它。
        let scoped =
            |key| f.plan.native.is_some() || f.plan.during.iter().any(|d| d.path.contains(key));
        for port in &f.plan.membranes {
            if port.optional && scoped(&port.key) {
                continue;
            }
            match port.present() {
                Some(p) => {
                    view.insert(port.key.clone(), p);
                }
                None if port.optional => {}
                None => return None,
            }
        }
        for n in &f.needs {
            if n.optional && scoped(&n.key) {
                continue;
            }
            match self.provider_of(&n.key, id) {
                Some(p) => {
                    view.insert(n.key.clone(), p);
                }
                None if self.serves_net(id, n) => {}
                None => match self.offers(id, n) {
                    Some(p) => {
                        view.insert(n.key.clone(), p);
                    }
                    None if n.optional => {}
                    None => return None,
                },
            }
        }
        Some(view)
    }

    /// 是否仍有别的已安装线把 key 解析到它身上（定义 54，L-Unload 的守卫）。
    fn relied(&self, id: StrandId) -> bool {
        self.strands.iter().any(|(gid, g)| {
            *gid != id
                && (g
                    .committed
                    .as_ref()
                    .is_some_and(|c| c.values().any(|p| *p == id))
                    || g.bindings.values().any(|ids| ids.contains(&id)))
        })
    }

    fn next_step(&self) -> Option<Step> {
        for (id, f) in &self.strands {
            if matches!(f.state, State::Active | State::Loading)
                && self.target(*id).as_ref() != f.committed.as_ref()
            {
                // 还在别人的名单里，先看别的。
                if self.walked(*id) {
                    continue;
                }
                return Some(if f.state == State::Active {
                    Step::Leave(*id)
                } else {
                    Step::Divert(*id)
                });
            }
        }
        if let Some(exit) = self.next_exit() {
            return Some(exit);
        }
        for (id, f) in &self.strands {
            if f.state == State::Unloading && !self.relied(*id) {
                return Some(Step::Unload(*id));
            }
        }
        for (id, f) in &self.strands {
            if f.state == State::Inactive {
                if let Some(view) = self.target(*id) {
                    if self.available(view.values()) {
                        return Some(Step::Begin(*id, view));
                    }
                }
            }
        }
        let runnable: Vec<StrandId> = self
            .strands
            .iter()
            .filter(|(_, f)| {
                f.state == State::Loading
                    && !f.pending
                    && self.available(f.committed.as_ref().unwrap().values())
            })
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
        self.next_entry()
    }

    fn name(&self, id: StrandId) -> String {
        self.strands
            .get(&id)
            .map(|f| f.name.clone())
            .unwrap_or_default()
    }

    // 等待异步事务时也要保留回滚空间，避免后到的线抢占旧版本的键和字段。
    fn admit_set(&self, new: &[Node], removed: &HashSet<StrandId>) -> Result<(), String> {
        self.admit_final(new, removed)?;
        for txn in &self.txns {
            let mut absent = removed.clone();
            absent.extend(&txn.members);
            let mut restored = new.to_vec();
            restored.extend(txn.fallbacks.values().map(Prepared::node));
            self.admit_final(&restored, &absent)?;
        }
        Ok(())
    }

    /// 检查一组变更之后的**最终配置**：现有线去掉 `removed`，加上 `new`。
    /// 端口、环和字段只需检查涉及新线的关系。act 还要检查由新线引入的别名。
    fn admit_final(&self, new: &[Node], removed: &HashSet<StrandId>) -> Result<(), String> {
        let old: Vec<Node> = self
            .strands
            .iter()
            .filter(|(id, _)| !removed.contains(id))
            .map(|(_, f)| Node {
                name: &f.name,
                plan: &f.plan,
                needs: &f.needs,
                gives: &f.gives,
            })
            .collect();
        let all: Vec<&Node> = old.iter().chain(new.iter()).collect();
        let mut addresses = HashSet::new();
        for m in all.iter().filter_map(|n| n.plan.native.as_ref()) {
            for addr in m.info.listens.keys() {
                if !addresses.insert(addr) {
                    return Err(format!("listen address conflict: {addr}"));
                }
            }
        }
        let provider = |key: &str| {
            all.iter()
                .position(|b| b.gives.iter().any(|g| g.key == key))
        };
        // 同一提供线可以给出多个键。提供方晚到时也要重新核对已有消费者。
        for (i, a) in all
            .iter()
            .enumerate()
            .filter(|(_, a)| !a.plan.acts.is_empty())
        {
            for act in &a.plan.acts {
                if !a.keys().any(|k| k == &act.provider) {
                    return Err(format!(
                        "{} does not declare the dependency {} of its `act`",
                        a.name, act.provider
                    ));
                }
                for b in &all[..i] {
                    for other in &b.plan.acts {
                        let same = act.provider == other.provider
                            || provider(&act.provider)
                                .is_some_and(|p| Some(p) == provider(&other.provider));
                        if !same {
                            continue;
                        }
                        if act.name == other.name && act.commutes != other.commutes {
                            return Err(format!(
                                "the `commutes` declarations of {}.{} do not match",
                                act.provider, act.name
                            ));
                        }
                        if !act.commutes && !other.commutes {
                            return Err(format!(
                                "X0821: {} and {} cannot both hold the `act` of provider {} exclusively",
                                a.name, b.name, act.provider
                            ));
                        }
                    }
                }
            }
        }
        for (i, a) in new.iter().enumerate() {
            a.plan.check()?;
            let me = old.len() + i;
            let others = || {
                all.iter()
                    .enumerate()
                    .filter(move |(j, _)| *j != me)
                    .map(|(j, b)| (j >= old.len(), *b))
            };
            // 提供不相交：每个 key 只有一个可能的提供方。
            for (_, b) in others() {
                a.plan.check_fields(b.plan, a.name, b.name)?;
                if let Some(g) = a
                    .gives
                    .iter()
                    .find(|g| b.gives.iter().any(|h| h.key == g.key))
                {
                    return Err(format!(
                        "strand {} provides key `{}`, but {} already provides it",
                        a.name, g.key, b.name
                    ));
                }
            }
            // 接口结构指纹：在装配期就把键名冲突和接口漂移挡下（论文 6.6 节）。
            // 头部声明是静态的，所以只要两两比对一次，之后无论谁先激活、谁后激活，接上的两端一定兼容。
            for (b_new, b) in others() {
                for n in a.needs {
                    if let Some(g) = b.gives.iter().find(|g| g.key == n.key) {
                        if a.plan.native.is_some() != b.plan.native.is_some() {
                            return Err(format!(
                                "the provider and the consumer of port {} use different ABI calling conventions",
                                g.key
                            ));
                        }
                        if let Some(proxy) = a.plan.native.as_ref().and_then(|m| m.proxy.as_ref()) {
                            proxy.check(b.plan, &n.iface)?;
                        }
                        iface::accepts(&g.iface, &n.iface).map_err(|e| {
                            format!(
                                "strand {} needs `{}`, but the interface of provider {} is not compatible: {e}",
                                a.name, n.key, b.name
                            )
                        })?;
                    }
                }
                for g in a.gives {
                    for n in b.needs.iter().filter(|n| n.key == g.key) {
                        let who = if b_new {
                            "the new consumer"
                        } else {
                            "the installed consumer"
                        };
                        if a.plan.native.is_some() != b.plan.native.is_some() {
                            return Err(format!(
                                "the provider and the consumer of port {} use different ABI calling conventions",
                                g.key
                            ));
                        }
                        iface::accepts(&g.iface, &n.iface).map_err(|e| {
                            format!(
                                "strand {} provides `{}`, which is not compatible with {who} {}: {e}",
                                a.name, g.key, b.name
                            )
                        })?;
                    }
                }
            }
            // 可选依赖到位时也会改变已提交的视图。漏掉这种环会导致双方反复拆出和激活。
            let mut stack: Vec<(String, Vec<String>)> = a
                .keys()
                .map(|key| (key.clone(), vec![key.clone()]))
                .collect();
            let mut seen: HashSet<usize> = HashSet::new();
            while let Some((key, path)) = stack.pop() {
                let Some(p) = provider(&key) else { continue };
                if p == me {
                    return Err(format!(
                        "strand {} would create a dependency cycle: {}",
                        a.name,
                        path.join(" → ")
                    ));
                }
                if seen.insert(p) {
                    for key in all[p].keys() {
                        let mut q = path.clone();
                        q.push(key.clone());
                        stack.push((key.clone(), q));
                    }
                }
            }
        }
        Ok(())
    }
}

/// 装配检查里的一个节点（现有线或待插入的新线）。
#[derive(Clone, Copy)]
struct Node<'a> {
    plan: &'a Plan,
    name: &'a str,
    needs: &'a [Need],
    gives: &'a [Give],
}

impl Node<'_> {
    fn keys(&self) -> impl Iterator<Item = &String> {
        self.needs
            .iter()
            .map(|n| &n.key)
            .chain(self.plan.during.iter().flat_map(|d| &d.path))
            .filter(|k| self.plan.membrane(k).is_none())
    }
}

impl Header {
    fn node<'a>(&'a self, plan: &'a Plan) -> Node<'a> {
        Node {
            name: &self.name,
            needs: &self.needs,
            gives: &self.gives,
            plan,
        }
    }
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
    saver: Option<v5::keep::Saver>,
    gateway: v5::net::Gateway,
    clock: x_execution::scheduler::Clock,
    images: Arc<Images>,
    inner: Arc<Mutex<Inner>>,
    orch: OrchLock,
    tools: Arc<ToolTable>,
    desk: Arc<Desk>,
    live_region_bytes: Arc<Meter>,
    wakeups: Arc<Wakeups>,
    runtime_no: u32,
    next_token: AtomicU32,
    parallelism: AtomicUsize,
}

struct Unpark(std::thread::Thread);
impl std::task::Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark()
    }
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
        Self::with_clock(loader, Default::default(), None)
    }

    /// 每个测试独立的虚拟时钟与就绪队列，仅运行受信任的 v6 镜像。
    pub fn for_test() -> Result<Runtime, String> {
        Self::with_clock(
            LoaderKind::Mapped,
            x_execution::scheduler::Clock::virtual_time(),
            None,
        )
    }

    fn with_clock(
        loader: LoaderKind,
        clock: x_execution::scheduler::Clock,
        testing: Option<Arc<v5::testing::Session>>,
    ) -> Result<Runtime, String> {
        let shadow = ShadowDir::new()?;
        let live_region_bytes = Meter::new();
        let wakeups = Arc::new(Wakeups::default());
        let inner = Arc::new_cyclic(|inner| {
            Mutex::new(Inner {
                images: Arc::new(Images {
                    loader,
                    shadow,
                    clock: clock.clone(),
                    membranes: membrane::Registry::new(wakeups.clone()),
                    testing,
                    live_region_bytes: live_region_bytes.clone(),
                    inner: inner.clone(),
                }),
                net_allow: Vec::new(),
                outbound: Default::default(),
                keys: Default::default(),
                projects: Default::default(),
                allowed: Default::default(),
                session_slots: Arc::new(tokio::sync::Semaphore::new(16)),
                patience: None,
                reweave_from: Vec::new(),
                manage: Default::default(),
                versions: None,
                walks: Default::default(),
                mismatched: HashSet::new(),
                store: None,
                replacing: Vec::new(),
                leased: Vec::new(),
                clock: clock.clone(),
                strands: BTreeMap::new(),
                next_id: 1,
                events: Vec::new(),
                txns: Vec::new(),
            })
        });
        let images = Locked::new(&inner).images.clone();
        let tools = Arc::new(ToolTable::default());
        let runtime_no = wake::register(&wakeups);
        Ok(Runtime {
            saver: None,
            gateway: Default::default(),
            clock,
            images,
            wakeups,
            runtime_no,
            next_token: AtomicU32::new(1),
            parallelism: AtomicUsize::new(
                std::thread::available_parallelism().map_or(1, |n| n.get()),
            ),
            orch: OrchLock::default(),
            inner,
            desk: Arc::new(Desk::new(tools.clone())),
            tools,
            live_region_bytes,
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
        let mut prepared = self.images.prepare(src, Arc::default())?;
        prepared.lineage.start = Some(prepared.plan.digest().to_owned());
        self.weave_latest(prepared)
    }

    /// 织入已经在内存里的镜像和工具说明。`at` 只用来在报错里称呼它，不会去读。
    pub fn weave_bytes(
        &self,
        at: &Path,
        image: &[u8],
        tools: Option<&[u8]>,
    ) -> Result<StrandId, String> {
        let _orch = self.orch.lock();
        if self.loader() == LoaderKind::System {
            return Err(format!("{}: the system loader needs a file", at.display()));
        }
        let mut prepared = self
            .images
            .prepare_given(image, at, tools)
            .map_err(|e| format!("{}: {e}", at.display()))?;
        prepared.lineage.start = Some(prepared.plan.digest().to_owned());
        self.weave_latest(prepared)
    }

    /// 自己绑定字段的线不使用版本记录：换线以后新版本不沿用这里的 Plan。
    pub fn weave_with(&self, src: &Path, plan: &Plan) -> Result<StrandId, String> {
        let _orch = self.orch.lock();
        self.weave_first(self.images.prepare(src, Arc::new(plan.clone()))?)
    }

    fn weave_first(&self, prepared: Prepared) -> Result<StrandId, String> {
        let id = {
            let mut inner = self.st();
            inner.admit_set(&[prepared.node()], &HashSet::new())?;
            Self::install(&mut inner, prepared)
        };
        self.settle();
        Ok(id)
    }

    pub fn loader(&self) -> LoaderKind {
        self.images.loader
    }

    // 整批通过装配检查后，安装本身不再读取镜像、执行入口或打开共享区。
    fn install(inner: &mut Inner, prepared: Prepared) -> StrandId {
        let Prepared {
            exports,
            keeps,
            mut lineage,
            lib,
            desc,
            header,
            plan,
        } = prepared;
        let id = Self::install_node(inner, header, plan, Some((lib, desc, keeps)), exports);
        let f = inner.strands.get_mut(&id).unwrap();
        f.swap = swap::Swap::slot(lineage.failure.take());
        f.lineage = lineage;
        id
    }

    fn install_node(
        inner: &mut Inner,
        header: Header,
        plan: Arc<Plan>,
        image: Option<(Image, *const StrandDesc, v5::keep::Handoff)>,
        exports: v5::remote::Exports,
    ) -> StrandId {
        let (lib, desc, keeps) = match image {
            Some((lib, desc, keeps)) => (Some(lib), desc, keeps),
            None => (None, std::ptr::null(), Default::default()),
        };
        let Header { name, needs, gives } = header;
        let id = inner.next_id;
        inner.next_id += 1;
        if plan.waits() {
            inner.allowed.prepare(&name, &needs);
        }
        inner.strands.insert(
            id,
            Strand {
                callbacks: Default::default(),
                exports,
                keeps,
                lasting: true,
                lineage: Default::default(),
                swap: Default::default(),
                cause: None,
                misfit: false,
                native: None,
                plan,
                bindings: BTreeMap::new(),
                running: None,
                quiet: BTreeMap::new(),
                leaving: None,
                memory: Arc::default(),
                name: name.clone(),
                lib,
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
                broke: None,
                frame: std::ptr::null_mut(),
                pending: false,
                token: 0,
            },
        );
        inner.events.push(Event::Inserted { id, name });
        id
    }

    /// 退役（O-Retire），随后推进到静止态；退役线拆出后被移除，镜像解除映射。
    /// 正被别的线遍历时（types.md 9.6），等那次遍历做完。
    pub fn unweave(&self, id: StrandId) {
        let _leaving = self.await_walks(|st| st.taken_with(id));
        let _orch = self.orch.lock();
        {
            let mut st = self.st();
            st.retire_all(id);
        }
        self.settle();
    }

    /// 整体拆出时同时标记所有线，防止可选依赖消失导致消费方在退出期间再次激活。
    pub fn unweave_all(&self) {
        let _orch = self.orch.lock();
        {
            let mut inner = self.st();
            // 终止尚未提交的换线，避免拆出过程中重新织入旧版本。
            for txn in std::mem::take(&mut inner.txns) {
                inner.close_old(txn);
            }
            for strand in inner.strands.values_mut() {
                strand.callbacks.close();
                strand.retired = true;
            }
        }
        self.settle();
        self.st().close_released(true);
    }

    /// 事务式热替换：等价于只含一项 `Replace` 的 [`Runtime::transaction`]。
    pub fn reweave(&self, old: StrandId, src: &Path) -> Result<StrandId, String> {
        self.transaction(&[Change::Replace(old, src)])
            .map(|ids| ids[0])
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
        let _leaving = self.await_walks(|_| {
            let old = |c: &Change| match c {
                Change::Replace(id, _) | Change::ReplaceWith(id, _, _) | Change::Retire(id) => {
                    Some(*id)
                }
                _ => None,
            };
            changes.iter().filter_map(old).collect()
        });
        // 先让已进入的 HTTP 请求在旧版上完成，再替换端口后面的实例。
        let _route = self.gateway.drain();
        let _orch = self.orch.lock();
        // 1. 所有镜像一次性准备，保留 Replace 的显式配对。出错时由 Image 析构释放。
        let mut staged = Vec::with_capacity(changes.len());
        let mut removed = HashSet::new();
        for change in changes {
            let old = match change {
                Change::Replace(id, _) | Change::ReplaceWith(id, _, _) | Change::Retire(id) => {
                    if self
                        .st()
                        .strands
                        .get(id)
                        .is_some_and(|s| s.plan.native.as_ref().is_some_and(|m| m.proxy.is_some()))
                    {
                        return Err("a remote proxy cannot be part of an image transaction; remove it with unweave".into());
                    }
                    if !self.st().strands.contains_key(id) || !removed.insert(*id) {
                        return Err(format!(
                            "strand {id} does not exist or appears twice in the transaction"
                        ));
                    }
                    Some(*id)
                }
                _ => None,
            };
            let new = match change {
                Change::Insert(src) | Change::Replace(_, src) => {
                    Some(self.images.prepare(src, Arc::default())?)
                }
                Change::InsertWith(src, p) | Change::ReplaceWith(_, src, p) => {
                    Some(self.images.prepare(src, Arc::new((*p).clone()))?)
                }
                Change::Retire(_) => None,
            };
            staged.push(Staged { old, new });
        }
        self.apply(staged, removed, manage::Origin::Host)
    }

    /// 事务的第 1 步之后。调用方已经等 HTTP 请求做完，并持有编排锁。
    fn apply(
        &self,
        staged: Vec<Staged>,
        removed: HashSet<StrandId>,
        origin: manage::Origin,
    ) -> Result<Vec<StrandId>, String> {
        let nodes: Vec<_> = staged
            .iter()
            .filter_map(|s| s.new.as_ref().map(Prepared::node))
            .collect();
        let by_host = matches!(origin, manage::Origin::Host);
        let unaffected = |e: String| match by_host {
            true => format!("{e}; nothing was changed"),
            false => e,
        };
        let mut fallbacks = BTreeMap::new();
        let _leaving;
        {
            let mut inner = self.st();
            inner.admit_set(&nodes, &removed).map_err(unaffected)?;
            // 调用方已经等过。刚好又开始的，这次就不动。
            let leaving = inner.depart(removed.iter().copied(), vec![]);
            if !leaving.clear(&self.wakeups.clone().into()) {
                return Err(unaffected(
                    "another strand is walking over a strand to be stopped; try again later".into(),
                ));
            }
            _leaving = leaving;
            for item in &staged {
                if let (Some(old), Some(new)) = (item.old, &item.new) {
                    v5::keep::check(&inner.strands[&old], &new.plan).map_err(unaffected)?;
                }
            }
            // 2. 旧镜像按实例号保留至整批提交，回滚不依赖源文件仍在原路径。
            for id in staged.iter().filter_map(|s| s.old) {
                let f = inner.strands.get_mut(&id).unwrap();
                f.callbacks.close();
                f.retired = true;
                let lineage = f.lineage();
                if let Some(lib) = f.lib.take() {
                    let header = Header {
                        name: f.name.clone(),
                        needs: f.needs.clone(),
                        gives: f.gives.clone(),
                    };
                    fallbacks.insert(
                        id,
                        Prepared {
                            exports: f.exports.clone(),
                            keeps: f.keeps.clone(),
                            lineage,
                            lib,
                            desc: f.desc,
                            header,
                            plan: f.plan.clone(),
                        },
                    );
                }
            }
            for (id, old) in &fallbacks {
                let mut ids = old.lineage.former.clone();
                ids.push(*id);
                inner.replacing.push(Moving {
                    ids,
                    name: old.header.name.clone(),
                    gives: old.header.gives.clone(),
                });
            }
        }
        self.advance(false);

        // 拆出过程中其他挂起事务可能完成。再次整批检查，避免只安装一部分成员。
        let mut members = Vec::with_capacity(nodes.len());
        let mut reason = None;
        {
            let mut inner = self.st();
            let check = inner
                .admit_set(&nodes, &HashSet::new())
                .and_then(|_| fallbacks.values().try_for_each(|old| old.keeps.check()));
            if let Err(msg) = check {
                reason = Some(msg.clone());
                inner.events.push(Event::Log {
                    id: 0,
                    name: "x_runtime".into(),
                    msg,
                });
            } else {
                for item in staged {
                    if let Some(mut new) = item.new {
                        if let Some(old) = item.old.and_then(|id| fallbacks.get(&id)) {
                            new.exports = old.exports.clone();
                            if new.plan.native.as_ref().is_some_and(|m| m.has_keeps()) {
                                new.keeps = old.keeps.fork();
                            }
                            new.lineage.start = old.lineage.start.clone();
                            new.lineage.former = old.lineage.former.clone();
                            item.old
                                .into_iter()
                                .for_each(|id| new.lineage.former.push(id));
                        }
                        let id = Self::install(&mut inner, new);
                        inner.strands.get_mut(&id).unwrap().lasting = false;
                        members.push(id);
                    }
                }
            }
            inner.replacing.clear();
            let limit = matches!(
                origin,
                manage::Origin::Managed(_) | manage::Origin::Update(_)
            )
            .then_some(inner.manage.limit());
            inner.txns.push(Txn {
                members: members.clone(),
                fallbacks,
                rolling_back: reason.is_some(),
                origin,
                limits: manage::Limits::new(limit, &self.wakeups),
                reason: reason.clone(),
            });
        }
        self.settle();

        // 回滚会移除新编号。事件可被其他线程取走，不能用它判定事务结果。
        let inner = self.st();
        if reason.is_some() || members.iter().any(|id| !inner.strands.contains_key(id)) {
            Err("a new strand did not activate, so all changes were rolled back".into())
        } else {
            Ok(members)
        }
    }

    /// 在静止点处理事务：全部成员 Active 则提交；有成员失败（或依赖不满足而停在 Inactive）则回滚。
    /// 返回是否做了改动（需要继续推进）。
    fn resolve_txns(&self) -> bool {
        let mut inner = self.st();
        inner.report_restored();
        let mut changed = inner.reap();
        let mut i = 0;
        while i < inner.txns.len() {
            let t = &inner.txns[i];
            let state = |id: &StrandId| {
                inner.strands.get(id).map(|f| {
                    // 条件块尚未完成的成员也可能失败，不能提前释放旧版本。
                    match f.state {
                        State::Active if f.running.is_some() || inner.unbound(*id, f).is_some() => {
                            State::Loading
                        }
                        State::Inactive if inner.target(*id).is_some() => State::Loading,
                        state => state,
                    }
                })
            };
            if t.rolling_back {
                if t.members.iter().all(|m| state(m).is_none()) {
                    // 新成员都已拆完、移除：把旧镜像装回去。
                    let t = inner.txns.remove(i);
                    inner.events.push(Event::RolledBack {
                        members: t.members.clone(),
                    });
                    // 即使同时有其他事务回滚，也不能只恢复部分成员。
                    let restored: Vec<_> = t.fallbacks.values().map(Prepared::node).collect();
                    if let Err(msg) = inner.admit_set(&restored, &HashSet::new()) {
                        inner.events.push(Event::Log {
                            id: 0,
                            name: "x_runtime".into(),
                            msg: format!("cannot assemble the old configuration again: {msg}"),
                        });
                        let msg = format!("cannot assemble the old version again: {msg}");
                        match &t.origin {
                            manage::Origin::Managed(order) => {
                                let failed = Err(swap::Refusal::Failed(msg));
                                order.finish(&mut inner, &t.members, &[], failed)
                            }
                            manage::Origin::Update(outcome) => {
                                let _ = outcome.set(Err(msg));
                            }
                            _ => {}
                        }
                        inner.close_old(t);
                        return true;
                    }
                    let own = matches!(t.origin, manage::Origin::Own);
                    let mut now = BTreeMap::new();
                    for (old_id, mut old) in t.fallbacks {
                        let name = old.header.name.clone();
                        inner.events.push(Event::Removed {
                            id: old_id,
                            name: name.clone(),
                            unmapped: None,
                        });
                        old.lineage.former.push(old_id);
                        // 重新织入以前就要记下，旧版本的织入体可能会读。
                        if own {
                            old.lineage.failure = t.reason.clone();
                        }
                        let id = Self::install(&mut inner, old);
                        now.insert(old_id, id);
                        if own {
                            inner.events.push(Event::Rewoven {
                                old: old_id,
                                id,
                                name,
                                error: t.reason.clone(),
                            });
                        }
                    }
                    let reason = t.reason.unwrap_or_default();
                    match t.origin {
                        manage::Origin::Managed(order) => {
                            let ids = order.targets().map(|id| now[&id]).collect();
                            inner.restore(order, ids, t.members, reason, &self.wakeups);
                        }
                        manage::Origin::Update(outcome) => {
                            let _ = outcome.set(Err(reason));
                        }
                        _ => {}
                    }
                    return true;
                }
                i += 1;
                continue;
            }
            let all_active = t.members.iter().all(|m| state(m) == Some(State::Active));
            let any_loading = t.members.iter().any(|m| state(m) == Some(State::Loading));
            let orphaned = inner.orphaned(&t.origin);
            let failed = orphaned
                || t.members
                    .iter()
                    .any(|m| matches!(state(m), None | Some(State::Failed)));
            // 织入体都做完了，只剩条件块。它可能一直等下去，过一会儿还没失败就不再等它。
            let woven = !failed
                && !self.clock.is_virtual()
                && t.members
                    .iter()
                    .all(|m| inner.strands[m].state == State::Active);
            let late = !woven && t.limits.expired();
            let culprit = t
                .members
                .iter()
                .find(|m| matches!(state(m), None | Some(State::Failed)))
                .or_else(|| t.members.iter().find(|m| state(m) != Some(State::Active)))
                .copied();
            if !failed && all_active || (woven && inner.txns[i].limits.settled(&self.wakeups)) {
                let t = inner.txns.remove(i);
                let origin = t.origin.clone();
                let old = t.fallbacks.keys().next().copied();
                for old in t.fallbacks.values() {
                    inner.forget_early(&old.header.name, &old.header.needs);
                }
                let members = inner.close_old(t);
                for id in &members {
                    inner.strands.get_mut(id).unwrap().lasting = true;
                }
                if let manage::Origin::Managed(order) = &origin {
                    inner.planted(order, &members);
                }
                inner.events.push(Event::Committed {
                    members: members.clone(),
                });
                if !matches!(origin, manage::Origin::Host | manage::Origin::Update(_)) {
                    inner.remember(&members);
                }
                match origin {
                    manage::Origin::Host => {}
                    manage::Origin::Own => {
                        let id = members[0];
                        let name = inner.name(id);
                        inner.events.push(Event::Rewoven {
                            old: old.unwrap(),
                            id,
                            name,
                            error: None,
                        });
                    }
                    manage::Origin::Managed(order) => {
                        order.finish(&mut inner, &members, &[], Ok(()))
                    }
                    manage::Origin::Update(outcome) => {
                        let _ = outcome.set(Ok(members));
                    }
                }
                changed = true;
            } else if any_loading && !failed && !late {
                i += 1;
            } else {
                // 静止了却没有全部激活：失败、被拆、或依赖不满足。整体回滚。
                let members = inner.txns[i].members.clone();
                if !matches!(inner.txns[i].origin, manage::Origin::Host) {
                    let mut why = match culprit {
                        _ if orphaned => "the strand that inserted it was removed".into(),
                        Some(id) if late && !failed => {
                            let what = inner.version(id);
                            format!(
                                "{what} did not finish activating within {:?}",
                                inner.manage.limit()
                            )
                        }
                        Some(id) => inner.why_inactive(id),
                        None => "the new version did not activate".into(),
                    };
                    if let (Some(id), true) = (culprit, members.len() > 1) {
                        why = format!("{}: {why}", inner.name(id));
                    }
                    inner.txns[i].reason = Some(why);
                }
                inner.txns[i].rolling_back = true;
                for m in &members {
                    if let Some(f) = inner.strands.get_mut(m) {
                        f.callbacks.close();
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
        self.advance(true);
        self.swap_ready();
        {
            let mut st = self.st();
            st.close_released(false);
            // 创建者已经离开的共享区，线停下以后才能关。
            for msg in self.images.membranes.sweep(|id| st.relied(id)) {
                st.events.push(Event::Log {
                    id: 0,
                    name: "x_runtime".into(),
                    msg,
                });
            }
        }
        self.prune_listeners();
    }

    fn advance(&self, allow_fire: bool) {
        let _orch = self.orch.lock();
        loop {
            for (owner, fault) in self.tools.take_faults() {
                self.blame(&fault, Some(owner));
            }
            self.take_wakeups();
            let step = self.st().next_step();
            match step {
                None => {
                    if self.resolve_txns() || (allow_fire && self.fire_next()) {
                        continue;
                    }
                    return;
                }
                Some(Step::Enter(id, index, providers)) => self.enter_scope(id, index, providers),
                Some(Step::Resume(id)) => self.resume_scope(id),
                Some(Step::Exit(id, index)) => self.exit_scope(id, index),
                Some(Step::Leave(id)) => {
                    let mut inner = self.st();
                    let name = inner.name(id);
                    let f = inner.strands.get_mut(&id).unwrap();
                    f.callbacks.close();
                    f.calls.close();
                    if let Some(proxy) = f.plan.native.as_ref().and_then(|m| m.proxy.as_ref()) {
                        proxy.close();
                    }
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
                    self.save_keeps(id);
                    let mut inner = self.st();
                    let f = inner.strands.get_mut(&id).unwrap();
                    f.native = None;
                    f.region = None;
                    f.memory = Arc::default();
                    f.bindings.clear();
                    f.frame = std::ptr::null_mut();
                    f.committed = None;
                    f.table.clear();
                    f.cause = f.faulted.take();
                    let failed = f.cause.is_some();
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
                    // 被事务接管的旧镜像直到提交或回滚才知道能否解除映射。
                    if let Some(lib) = f.lib {
                        inner.leased.push(swap::Leased {
                            id,
                            name: f.name,
                            lib,
                            lease: f.lineage.lease,
                        });
                        inner.close_released(false);
                    } else if f.plan.native.as_ref().is_some_and(|m| m.proxy.is_some()) {
                        inner.events.push(Event::Removed {
                            id,
                            name: f.name,
                            unmapped: None,
                        });
                    }
                }
            }
        }
    }

    /// 按 LIFO 执行累加器里的逆操作。执行期间不持有借用：逆操作可能调用别的线。
    fn run_inverses(&self, id: StrandId) -> usize {
        // 逆操作可能比工具更晚登记。执行第一条逆操作前就要等在途调用结束。
        let calls = self.st().strands[&id].calls.clone();
        calls.close();
        // 挂起的 during 仍持有执行权。帧的析构也必须在状态锁外执行。
        let interrupted = self.st().strands.get_mut(&id).unwrap().running.take();
        drop(interrupted);
        calls.wait_idle();
        let pending = self
            .st()
            .strands
            .get_mut(&id)
            .unwrap()
            .native
            .as_mut()
            .map(|v| (v.task.take(), std::mem::take(&mut v.pending)));
        drop(pending);
        let (acc, quiet) = {
            let mut inner = self.st();
            let f = inner.strands.get_mut(&id).unwrap();
            (std::mem::take(&mut f.acc), std::mem::take(&mut f.quiet))
        };
        drop(quiet);
        let mut n = 0;
        for inv in acc.into_iter().rev() {
            n += match &inv {
                Inverse::Host { effects, .. } => effects.undo_count(),
                _ => 1,
            };
            match inv {
                Inverse::Host { scope, effects } => {
                    self.clock.block_on(effects.unwind());
                    if let Some(index) = scope {
                        self.finish_exit(id, index);
                    }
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
        let view = f.committed.as_ref().unwrap();
        if let Err(msg) = f
            .plan
            .membranes
            .iter()
            .filter(|m| view.contains_key(&m.key))
            .try_for_each(membrane::Port::check)
        {
            drop(inner);
            self.fail_host(id, msg);
            self.fail_activation(id, ERR_UNAVAILABLE, None);
            return;
        }
        // 代理只发布键，不向调用方暴露本机函数指针或分配激活帧。
        if f.plan.native.as_ref().is_some_and(|m| m.proxy.is_some()) {
            f.table.insert(f.gives[0].key.clone(), std::ptr::null());
            f.state = State::Active;
            f.calls.publish();
            f.token = 0;
            let name = f.name.clone();
            inner.events.push(Event::Begin {
                id,
                name: name.clone(),
            });
            inner.events.push(Event::Activated { id, name });
            return;
        }
        if let Some(spec) = &f.plan.native {
            match v5::Instance::new(spec, live.clone()) {
                Ok(native) => f.native = Some(native),
                Err(msg) => {
                    drop(inner);
                    self.fail_host(id, msg);
                    self.fail_activation(id, x_abi::ERR_OOM, None);
                    return;
                }
            }
        }
        let mut region = Region::new(live);
        let (size, align) = unsafe { ((*f.desc).frame_size, (*f.desc).frame_align.max(1)) };
        f.frame = if size == 0 {
            std::ptr::null_mut()
        } else {
            match region.try_alloc(size, align) {
                Ok(p) => {
                    unsafe { std::ptr::write_bytes(p, 0, size) };
                    p
                }
                Err(Some(msg)) => {
                    drop(inner);
                    self.fail_host(id, msg);
                    self.fail_activation(id, x_abi::ERR_OOM, None);
                    return;
                }
                Err(None) => std::ptr::null_mut(),
            }
        };
        f.memory = Arc::new(Mutex::new(Owner::new(self.live_region_bytes.counter())));
        f.region = Some(region);
        let name = f.name.clone();
        inner.events.push(Event::Begin { id, name });
        if size != 0 && inner.strands[&id].frame.is_null() {
            drop(inner);
            self.fail_activation(id, x_abi::ERR_OOM, None);
        } else if inner.strands[&id]
            .plan
            .native
            .as_ref()
            .is_some_and(|m| m.has_keeps())
        {
            let slot = inner.strands[&id].keeps.clone();
            drop(inner);
            if let Err(msg) = self.restore_keeps(id, slot) {
                self.fail_host(id, msg);
                self.fail_activation(id, ERR_FAULT, None);
            }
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
                        x_execution::thread("x-activate")
                            .spawn_scoped(sc, move || {
                                part.iter().map(|id| self.run_step(*id)).collect::<Vec<_>>()
                            })
                            .expect("the host cannot start a new thread")
                    })
                    .collect();
                handles
                    .into_iter()
                    .flat_map(|h| {
                        h.join()
                            .expect("the activation thread stopped unexpectedly")
                    })
                    .collect()
            })
        };
        for (id, (rc, culprit)) in ids.iter().zip(results) {
            self.finish_step(*id, rc, culprit);
        }
    }

    fn workers(&self) -> usize {
        if self.clock.is_virtual() {
            1
        } else {
            self.parallelism.load(Ordering::Relaxed).max(1)
        }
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
        if unsafe { (*desc).abi_version } >= x_abi::v5::VERSION {
            return self.run_v5_step(id, unsafe { (*desc).activate as usize }, frame as usize);
        }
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
                if let Some(hook) = f.plan.weave.clone() {
                    drop(inner);
                    if let Err(msg) = self.run_context(id, &[], None, |cx| hook(cx)) {
                        self.st().events.push(Event::Log { id, name, msg });
                        self.fail_activation(id, ERR_UNAVAILABLE, None);
                        return;
                    }
                    inner = self.st();
                    if inner.strands[&id].faulted.is_some() {
                        drop(inner);
                        self.fail_activation(id, ERR_FAULT, None);
                        return;
                    }
                }
                let f = inner.strands.get_mut(&id).unwrap();
                f.state = State::Active;
                f.calls.publish();
                f.exports.publish(id, &f.plan, &f.gives);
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
            f.native = None;
            f.region = None;
            f.memory = Arc::default();
            f.bindings.clear();
            f.frame = std::ptr::null_mut();
            f.committed = None;
            f.table.clear();
            f.pending = false;
            f.token = 0;
            // 故障出在别的线（比如激活时调用的提供方）：本线没有故障，回到 Inactive，
            // 等那个提供方被拆掉、换上新的之后再激活。
            f.cause = f.faulted.take();
            let innocent = culprit.is_some_and(|c| c != id) && f.cause.is_none();
            if !innocent && f.cause.is_none() {
                f.cause = Some(format!("weaving failed with code {rc}"));
            }
            f.state = if innocent {
                State::Inactive
            } else {
                State::Failed
            };
            let name = f.name.clone();
            inner.events.push(Event::Failed { id, name, code: rc });
        }
    }

    /// 让正停在 [`Runtime::run_until`] 里的线程马上再看一次它的条件。
    pub fn nudge(&self) {
        self.wakeups.notify();
    }

    /// 编排线程等待唤醒：反复推进生命周期，直到 `done` 成立或超时。返回 `done` 是否成立。
    pub fn run_until(&self, timeout: Duration, done: impl Fn(&Runtime) -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let seen = self.wakeups.epoch();
            self.settle();
            if done(self) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            // 父进程限时仍按真实时间。只有完全没有就绪任务才推进测试时钟。
            if self.clock.is_virtual() {
                if !self.clock.tick() {
                    return false;
                }
            } else {
                self.wakeups.wait(seen, deadline - now);
            }
        }
    }

    /// 织入体、条件块一直在计算时，编排最多等它这么久，然后当作它停在等待上，先去做别的。
    /// 默认一直等：织入体里有死循环时，别的线也织入不了、拆不掉。
    /// 换线有时限的（[`Runtime::set_replace_timeout`]），不设也最多等 1 秒。
    pub fn set_weave_patience(&self, limit: Duration) {
        self.st().patience = Some(limit);
    }

    /// 等一次调用的结果。调用迟迟不结束时，这个线程顺便推进编排：
    /// 调用可能正在等一件要由编排来做的事，例如依赖离开、换线，而宿主又在等它。
    /// 到 `limit` 的时间还没有结束，就调用一次里面的函数，再等它收尾。
    fn attend<T>(
        &self,
        job: x_execution::scheduler::Job<T>,
        mut limit: Option<(Duration, impl FnOnce())>,
    ) -> T {
        use std::future::Future;
        /// 短的调用不去碰编排。
        const PATIENCE: Duration = Duration::from_millis(20);
        if self.clock.is_virtual() || x_execution::scheduler::on_worker() || self.orch.held() {
            let mut job = std::pin::pin!(job);
            let delay = limit.as_ref().map(|l| l.0).unwrap_or_default();
            let mut alarm = std::pin::pin!(self.clock.sleep(delay));
            return self.clock.block_on(std::future::poll_fn(|cx| {
                if limit.is_some() && alarm.as_mut().poll(cx).is_ready() {
                    limit.take().unwrap().1()
                }
                job.as_mut().poll(cx)
            }));
        }
        let start = Instant::now();
        // 返回还能等多久，到时候了就调用。
        let mut left = || {
            let left = limit.as_ref()?.0.saturating_sub(start.elapsed());
            if left.is_zero() {
                limit.take()?.1();
                return None;
            }
            Some(left)
        };
        let mut job = std::pin::pin!(job);
        let waker = std::task::Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut poll = || {
            let mut cx = std::task::Context::from_waker(&waker);
            job.as_mut().poll(&mut cx)
        };
        let patient = Instant::now() + PATIENCE;
        loop {
            if let std::task::Poll::Ready(v) = poll() {
                return v;
            }
            let rest = patient.saturating_duration_since(Instant::now());
            if rest.is_zero() {
                break;
            }
            std::thread::park_timeout(left().map_or(rest, |l| l.min(rest)));
        }
        let _helper = self.wakeups.help();
        loop {
            if let std::task::Poll::Ready(v) = poll() {
                return v;
            }
            let left = left();
            if self.wakeups.pending() {
                self.settle();
            } else if let Some(left) = left {
                std::thread::park_timeout(left);
            } else {
                std::thread::park();
            }
        }
    }

    /// 是否还有等待唤醒的激活、条件块、静止点动作或换线请求。
    pub fn has_pending(&self) -> bool {
        let st = self.st();
        st.strands.values().any(|f| {
            (f.state == State::Loading && f.pending)
                || f.running.is_some()
                || !f.quiet.is_empty()
                || f.wants_swap()
        }) || st.manage.waiting()
    }

    /// 这根线是否在等别的程序创建共享区。
    pub fn awaits_membrane(&self, id: StrandId) -> bool {
        self.st().strands.get(&id).is_some_and(|f| {
            f.state == State::Inactive
                && !f.retired
                && f.plan.membranes.iter().any(|m| m.missing().is_some())
        })
    }

    /// 这根线缺少的必需依赖。
    pub fn missing(&self, id: StrandId) -> Vec<String> {
        let st = self.st();
        if st.strands.contains_key(&id) {
            st.missing(id)
        } else {
            vec![]
        }
    }

    /// 同 [`Runtime::missing`]，只有依赖，是键和接口的全名，宿主据此说怎样补上。
    pub fn missing_needs(&self, id: StrandId) -> Vec<(String, String)> {
        let st = self.st();
        if !st.strands.contains_key(&id) {
            return vec![];
        }
        let needs = st.lacking(id);
        needs
            .map(|n| (n.key.clone(), n.iface.name.clone()))
            .collect()
    }

    /// 线现在用不了的原因里，宿主要区别对待的几种，给程序看。
    pub fn down_code(&self, id: StrandId) -> Option<DownCode> {
        let st = self.st();
        let f = st.strands.get(&id)?;
        match f.state {
            State::Failed if f.misfit => Some(DownCode::SavedData),
            State::Inactive if f.faulted.is_none() && !st.missing(id).is_empty() => {
                Some(DownCode::MissingDependency)
            }
            _ => None,
        }
    }

    // ---------- 查询 ----------

    pub fn state(&self, id: StrandId) -> Option<State> {
        self.st().strands.get(&id).map(|f| f.state)
    }

    pub fn strand_name(&self, id: StrandId) -> Option<String> {
        self.st().strands.get(&id).map(|f| f.name.clone())
    }

    /// 线现在能不能用。`id` 可以是它以前的任何一个编号，已经拆出时为空。
    pub fn health(&self, id: StrandId) -> Option<Health> {
        let st = self.st();
        if st.in_transit(id) || st.txns.iter().any(|t| t.members.contains(&id)) {
            return Some(Health::Busy);
        }
        let (id, f) = st
            .strands
            .iter()
            .find(|(now, f)| **now == id || f.lineage.former.contains(&id))?;
        // 自换请求提交后，另一个线程可能已经取走请求、还没装入新版本。
        // 这段时间不能把即将关闭的旧调用队列当成可用。
        if f.wants_swap() || f.leaving.is_some() || st.txns.iter().any(|t| t.members.contains(id)) {
            return Some(Health::Busy);
        }
        Some(match f.state {
            State::Active if f.faulted.is_none() && !f.retired => Health::Active,
            State::Failed => {
                Health::Down(f.cause.clone().unwrap_or_else(|| "not activated".into()))
            }
            State::Inactive => {
                let missing = st.missing(*id);
                // 提供方可能马上就好。
                let coming = !st.txns.is_empty()
                    || st.strands.values().any(|f| {
                        matches!(f.state, State::Loading | State::Unloading) || f.faulted.is_some()
                    });
                if missing.is_empty() || coming {
                    Health::Busy
                } else {
                    Health::Down(format!("missing dependency {}", missing.join(", ")))
                }
            }
            _ => Health::Busy,
        })
    }

    /// 依赖来去以后，这根线安定下来没有：激活好了或者确定起不来，能进的 `during` 都进完了。
    pub fn settled(&self, id: StrandId) -> bool {
        if self.health(id) == Some(Health::Busy) {
            return false;
        }
        let st = self.st();
        let mut all = st.strands.iter();
        let f = all.find(|(now, f)| **now == id || f.lineage.former.contains(&id));
        f.is_none_or(|(id, f)| {
            f.state != State::Active || f.running.is_none() && st.unbound(*id, f).is_none()
        })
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
        let many = f.plan.native.as_ref().map(|m| &m.many);
        let many = many.into_iter().flat_map(|m| {
            let needs = m.needs.iter();
            let needs = needs.map(|n| format!("need {}: {} many", n.key, n.iface));
            let gives = m.gives.iter();
            needs.chain(gives.map(|g| format!("give {}: {} many", g.key, g.iface)))
        });
        needs.chain(gives).chain(many).collect()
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
        self.execute_with(id, |cx| body(cx.effects))
    }

    /// 和 execute 共用队列。回调获得依赖端口、线内存和调用暂存区。
    /// 登记 after_quiet 后，由编排方在调用返回后推进 settle。
    pub fn execute_with<T, E>(
        &self,
        id: StrandId,
        body: impl FnOnce(&mut Context<'_>) -> Result<T, E>,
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
        let turn = calls.enter()?;
        let result = self.run_context(id, &[], None, body);
        let failed = !calls.is_open() && self.st().strands[&id].faulted.is_some();
        drop(turn);
        if failed {
            self.settle();
            if result.is_ok() {
                return Err(QueueError::Poisoned);
            }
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
            "{}; the failing instruction is at {}+{:#x}",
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
            at: None,
        });
        Some(culprit)
    }

    /// 限制此运行时所有线合用的内存。只影响以后的申请，不收回已经分配的块。
    pub fn limit_memory(&self, bytes: usize) {
        self.live_region_bytes.set_limit(bytes);
    }

    /// 所有线内存区当前占用的字节数，包括保存数据的副本。全部拆出后应为 0。
    pub fn live_region_bytes(&self) -> usize {
        self.live_region_bytes.live()
    }

    pub fn shadow_dir(&self) -> &Path {
        self.images.shadow.path()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    #[test]
    fn file_and_memory_use_the_same_image_and_tool() {
        let dir = std::env::temp_dir().join(format!("x-weave-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let src = dir.join("tiny.x");
        fs::write(&src, "/// 示例。\nstrand Main @1 {\n    /// 返回一个数。\n    tool answer() -> I64 {\n        return 42\n    }\n}\n").unwrap();
        let compiler = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join(format!("x{}", std::env::consts::EXE_SUFFIX));
        let mut build = if compiler.is_file() {
            Command::new(compiler)
        } else {
            let mut cargo = Command::new(env!("CARGO"));
            cargo.args(["run", "--offline", "-p", "x", "--"]);
            cargo
        };
        assert!(build
            .arg("build")
            .arg(src)
            .args(["--offline", "--out"])
            .arg(&dir)
            .status()
            .unwrap()
            .success());
        let file = dir.join("tiny.Main.xs");
        let bytes = fs::read(&file).unwrap();
        let docs = fs::read(file.with_extension("tools.json")).unwrap();
        let at = dir.join("absent/tiny.Main.xs");
        let run = |from_file| {
            let rt = Runtime::new().unwrap();
            let id = if from_file {
                rt.weave(&file).unwrap()
            } else {
                rt.weave_bytes(&at, &bytes, Some(&docs)).unwrap()
            };
            let mut info = rt.image_info(id).unwrap();
            assert_eq!(&info.path, if from_file { &file } else { &at });
            info.path.clear();
            assert!(info.tool_document.is_some());
            // 此工具无参数，结果为一个 I64。
            let result = unsafe { rt.invoke_tool_v5(id, "answer", vec![], 8) }.unwrap();
            assert_eq!(result.bytes(), 42i64.to_le_bytes());
            assert!(!rt.shadow_dir().exists());
            format!("{info:?}")
        };
        assert_eq!(run(true), run(false));
        let rt = Runtime::new().unwrap();
        let id = rt.weave_bytes(&file, &bytes, None).unwrap();
        assert_eq!(
            rt.image_info(id).unwrap().tool_pairing,
            v5::ToolPairing::Missing
        );
        let system = Runtime::with_loader(LoaderKind::System).unwrap();
        assert!(system.weave_bytes(&file, &bytes, Some(&docs)).is_err());
        assert!(!system.shadow_dir().exists());
        fs::remove_dir_all(dir).unwrap();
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
        return Err(format!(
            "the activation frame of strand {name} has an invalid alignment"
        ));
    }
    let port = |p: &Port| -> Result<(String, IfaceInfo), String> {
        let key = lib.text(p.key)?;
        let info =
            IfaceInfo::read(lib, p.iface).map_err(|e| format!("`{key}` of strand {name}: {e}"))?;
        Ok((key, info))
    };
    let mut needs = Vec::new();
    let mut keys = HashSet::new();
    for p in lib.table(d.needs, d.needs_len)? {
        let (key, iface) = port(p)?;
        let base = key.strip_suffix('?').unwrap_or(&key);
        if base.is_empty() || !keys.insert(base.to_owned()) {
            return Err(format!(
                "strand {name} has an empty or duplicate dependency key: `{key}`"
            ));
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
            return Err(format!(
                "strand {name} has an empty or duplicate provided key: `{key}`"
            ));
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
            f.faulted = Some(format!("a host callback got an invalid argument: {key}"));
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

extern "win64" fn host_get(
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
        return violation(rt, id, "get: invalid key pointer", ERR_BAD_POINTER);
    };
    let Some(want) = iface::probe_chain(want) else {
        return violation(
            rt,
            id,
            "get: invalid interface description pointer",
            ERR_BAD_POINTER,
        );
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
                .filter(|pf| pf.native.is_none())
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
                violation(rt, id, "get: invalid out pointer", ERR_BAD_POINTER)
            }
        }
    }
}

extern "win64" fn host_provide(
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
        return violation(rt, id, "provide: invalid key pointer", ERR_BAD_POINTER);
    };
    let Some(actual) = iface::probe_chain(iface) else {
        return violation(
            rt,
            id,
            "provide: invalid interface description pointer",
            ERR_BAD_POINTER,
        );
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

extern "win64" fn host_alloc(ctx: *mut c_void, size: usize, align: usize) -> *mut u8 {
    let Ok((rt, id, _s)) = enter(ctx) else {
        return std::ptr::null_mut();
    };
    let mut inner = rt.st();
    match inner.strands.get_mut(&id).and_then(|f| f.region.as_mut()) {
        Some(r) => r.alloc(size, align),
        None => std::ptr::null_mut(),
    }
}

extern "win64" fn host_effect(ctx: *mut c_void, inverse: InverseFn, data: *mut c_void) {
    let Ok((rt, id, _s)) = enter(ctx) else { return };
    if !owns_code(rt, id, inverse as usize) {
        violation(
            rt,
            id,
            "effect: the inverse operation is not in the strand image",
            ERR_BAD_POINTER,
        );
        return;
    }
    rt.st()
        .strands
        .get_mut(&id)
        .unwrap()
        .acc
        .push(Inverse::Custom { f: inverse, data });
}

extern "win64" fn host_tool(ctx: *mut c_void, name: XStr, f: ToolFn, data: *mut c_void) -> i32 {
    let (rt, id, _s) = match enter(ctx) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let Some(name) = read_str(name, MAX_KEY) else {
        return violation(rt, id, "tool: invalid name pointer", ERR_BAD_POINTER);
    };
    if !owns_code(rt, id, f as usize) {
        return violation(
            rt,
            id,
            "tool: the tool function is not in the strand image",
            ERR_BAD_POINTER,
        );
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

extern "win64" fn host_offer(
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
        return violation(rt, id, "offer: invalid name pointer", ERR_BAD_POINTER);
    };
    if !owns_code(rt, id, draft as usize) || !owns_code(rt, id, apply as usize) {
        return violation(
            rt,
            id,
            "offer: the function is not in the strand image",
            ERR_BAD_POINTER,
        );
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

extern "win64" fn host_waker(ctx: *mut c_void) -> u64 {
    let Ok((rt, id, _s)) = enter(ctx) else {
        return 0;
    };
    rt.st().strands.get(&id).map_or(0, |f| f.token)
}

extern "win64" fn host_log(ctx: *mut c_void, msg: XStr) {
    let Ok((rt, id, _s)) = enter(ctx) else { return };
    let Some(msg) = read_str(msg, 64 * 1024) else {
        violation(rt, id, "log: invalid message pointer", ERR_BAD_POINTER);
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
