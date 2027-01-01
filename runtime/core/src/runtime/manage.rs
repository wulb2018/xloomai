//! 主控线替换、插入、拆出别的线。线内的请求在这里检查、等人同意、排队，由编排线程执行，做完才把结果交回去。
use super::*;
use plugins::{Plug, Plugins};
use std::collections::VecDeque;
use std::sync::OnceLock;
use std::task::Waker;
use swap::Refusal;
use tokio::sync::oneshot;
use x_execution::scheduler::{notify_at, Timer};

/// 新版本超过这么久没有激活就退回。
const LIMIT: Duration = Duration::from_secs(30);
/// 织入体都做完以后，条件块再给这么久。条件块可以一直等下去，不能等它结束才算换好。
const GRACE: Duration = Duration::from_secs(1);

/// 宿主放行的一项：哪根主控线，可以换哪个依赖，新镜像从哪个目录拿。
struct Grant {
    strand: String,
    key: String,
    root: PathBuf,
}

type Approver = Arc<dyn Fn(Approval) + Send + Sync>;

pub(super) struct Manager {
    grants: Vec<Grant>,
    approver: Option<Approver>,
    limit: Duration,
    orders: VecDeque<Arc<Order>>,
    /// 已经退回、正在重新激活旧版本的请求。
    restoring: Vec<Restoring>,
    count: u64,
    pub(super) plugins: Plugins,
}

struct Restoring {
    order: Arc<Order>,
    /// 旧版本的新编号。
    now: Vec<StrandId>,
    /// 试着织入过的新线。
    tried: Vec<StrandId>,
    /// 动手以前就没有在运行的，装回来以后也不等它。
    lame: Vec<StrandId>,
    reason: String,
    limits: Limits,
}

impl Default for Manager {
    fn default() -> Self {
        Self {
            grants: Vec::new(),
            approver: None,
            limit: LIMIT,
            orders: VecDeque::new(),
            restoring: Vec::new(),
            count: 0,
            plugins: Plugins::default(),
        }
    }
}

impl Manager {
    pub(super) fn permits(&self, image: &Path) -> bool {
        self.grants.iter().any(|g| image.starts_with(&g.root))
    }
    pub(super) fn limit(&self) -> Duration {
        self.limit
    }
    /// 有还没开始执行的请求。
    pub(super) fn waiting(&self) -> bool {
        self.orders
            .iter()
            .any(|o| o.images.lock().unwrap().is_some())
    }
    /// 有请求排着队要换掉、拆出它。
    pub(super) fn awaited(&self, id: StrandId) -> bool {
        let mut orders = self.orders.iter();
        orders.any(|o| o.pending() && o.targets().any(|t| t == id))
    }
}

/// 一次替换里的一根线。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    /// 主控线里的依赖名。换掉自己插入的线时没有，是空的。
    pub key: String,
    pub name: String,
    pub old: StrandId,
    /// 现在的编号。没有动过时和 `old` 相同，退回以后是旧版本的新编号。
    pub id: StrandId,
    /// 旧镜像和新镜像的 SHA-256。
    pub before: String,
    pub after: String,
    /// 新版本比旧版本多要的权限。
    pub added: Vec<String>,
}

/// 一次请求里新插入的一根线。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Insertion {
    pub name: String,
    /// 织入时的编号，还没有织入过时为空。请求没有做成时它已经拆出了。
    pub id: Option<StrandId>,
    /// 镜像的 SHA-256。
    pub image: String,
    /// 它要的权限。
    pub added: Vec<String>,
}

/// 一次请求里拆出的一根线。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub name: String,
    pub old: StrandId,
    /// 没有做成、又装回来以后的编号。没有动过时和 `old` 相同，拆出了为空。
    pub id: Option<StrandId>,
}

/// 主控线的一次请求：替换依赖的提供方，或者插入、拆出线。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgrade {
    /// 请求的序号，从 1 开始。
    pub request: u64,
    /// 发起请求的主控线。
    pub by: StrandId,
    pub name: String,
    /// 换成新版本的。
    pub members: Vec<Replacement>,
    pub inserted: Vec<Insertion>,
    /// 包括这些线自己插入的。
    pub removed: Vec<Removal>,
}

impl Upgrade {
    /// 要停下的各根线，先是换掉的，再是拆出的。
    pub(super) fn targets(&self) -> impl Iterator<Item = StrandId> + '_ {
        let members = self.members.iter().map(|m| m.old);
        members.chain(self.removed.iter().map(|r| r.old))
    }
    /// 要人同意的权限。
    fn widens(&self) -> bool {
        let members = self.members.iter().map(|m| &m.added);
        let mut all = members.chain(self.inserted.iter().map(|i| &i.added));
        all.any(|added| !added.is_empty())
    }
}

/// 等人决定的请求。丢掉它等于不同意。
pub struct Approval {
    upgrade: Upgrade,
    before: Vec<v5::ImageInfo>,
    after: Vec<v5::ImageInfo>,
    answer: oneshot::Sender<bool>,
}

impl Approval {
    pub fn upgrade(&self) -> &Upgrade {
        &self.upgrade
    }
    /// 各根线新旧镜像的声明和工具说明，顺序和 `members` 相同。
    pub fn images(&self) -> impl Iterator<Item = (&v5::ImageInfo, &v5::ImageInfo)> {
        self.before.iter().zip(&self.after)
    }
    /// 新插入的各根线的声明和工具说明，顺序和 `inserted` 相同。
    pub fn inserted(&self) -> impl Iterator<Item = &v5::ImageInfo> {
        self.after.iter().skip(self.before.len())
    }
    /// 返回 false 表示主控线已经不等了。
    pub fn approve(self) -> bool {
        self.answer.send(true).is_ok()
    }
    pub fn reject(self) -> bool {
        self.answer.send(false).is_ok()
    }
}

/// 排队等编排线程执行的请求。
pub(super) struct Order {
    upgrade: Upgrade,
    /// 先是换上的，再是新插入的，顺序和 `upgrade` 里的相同。
    images: Mutex<Option<Vec<Prepared>>>,
    done: Mutex<Option<oneshot::Sender<Result<(), Refusal>>>>,
    plug: Option<Plug>,
    /// 动手时没有在运行的目标。坏了的插件也可以拆、可以换。
    lame: OnceLock<Vec<StrandId>>,
    /// 发起它的调用外面正在进行的遍历。
    walks: Vec<u64>,
    /// 轮到它了，正在等遍历这些线的做完。
    leaving: Mutex<Option<walks::Departing>>,
}

/// 发起请求的调用是怎么来的。
pub(super) struct From {
    /// 一路经过的线。
    pub(super) callers: Vec<StrandId>,
    /// 一路上正在进行的遍历。
    pub(super) walks: Vec<u64>,
}

impl Order {
    /// 报告结果，只有第一次有效。`new` 是织入过的新线。
    /// `back` 是退回以后换掉的、拆出的各根线的编号，没有退回时为空。
    pub(super) fn finish(
        &self,
        st: &mut Inner,
        new: &[StrandId],
        back: &[StrandId],
        result: Result<(), Refusal>,
    ) {
        let Some(done) = self.done.lock().unwrap().take() else {
            return;
        };
        let mut upgrade = self.upgrade.clone();
        let kept = upgrade.members.len();
        let now = if result.is_ok() { new } else { back };
        for (member, id) in upgrade.members.iter_mut().zip(now) {
            member.id = *id;
        }
        for (line, id) in upgrade.inserted.iter_mut().zip(new.iter().skip(kept)) {
            line.id = Some(*id);
        }
        for (i, line) in upgrade.removed.iter_mut().enumerate() {
            line.id = match result.is_ok() {
                true => None,
                false => back.get(kept + i).copied().or(line.id),
            };
        }
        let error = result.as_ref().err().map(Refusal::describe);
        st.events.push(Event::Replaced { upgrade, error });
        if let Some(plug) = &self.plug {
            plug.turn.release();
        }
        self.leaving.lock().unwrap().take();
        let _ = done.send(result);
    }
    pub(super) fn plug(&self) -> Option<&Plug> {
        self.plug.as_ref()
    }
    pub(super) fn upgrade(&self) -> &Upgrade {
        &self.upgrade
    }
    /// 还没有开始换，发起方也还在等。
    fn pending(&self) -> bool {
        self.images.lock().unwrap().is_some()
    }
    /// 要停下的各根线，先是换掉的，再是拆出的。
    pub(super) fn targets(&self) -> impl Iterator<Item = StrandId> + '_ {
        self.upgrade.targets()
    }
}

/// 发起方还在等的凭据。它不等了，没开始的请求就作废；已经开始的照常做完。
struct Ticket(Arc<Order>);
impl Drop for Ticket {
    fn drop(&mut self) {
        let images = self.0.images.lock().unwrap().take();
        if let (Some(_), Some(plug)) = (&images, &self.0.plug) {
            plug.turn.release();
        }
        self.0.leaving.lock().unwrap().take();
        drop(images)
    }
}

/// [`Runtime::update`] 的结果，事务做完才有。
pub(super) type Outcome = Arc<OnceLock<Result<Vec<StrandId>, String>>>;

/// 事务是谁发起的，决定结果告诉谁。
#[derive(Clone)]
pub(super) enum Origin {
    Host,
    /// 宿主按名字换新版本，要知道结果和原因。
    Update(Outcome),
    /// 线换掉自己。
    Own,
    Managed(Arc<Order>),
}

/// 事务的两个时限，到点时由计时器叫醒编排线程。
#[derive(Default)]
pub(super) struct Limits {
    /// 新版本要在这之前激活。
    activate: Option<(Instant, Timer)>,
    /// 条件块最多等到这时候。
    settle: Option<(Instant, Timer)>,
}

impl Limits {
    pub(super) fn new(activate: Option<Duration>, wakeups: &Arc<Wakeups>) -> Self {
        Self {
            activate: activate.map(|t| alarm(t, wakeups)),
            settle: None,
        }
    }
    pub(super) fn timed(&self) -> bool {
        self.activate.is_some()
    }
    pub(super) fn expired(&self) -> bool {
        self.activate
            .as_ref()
            .is_some_and(|(t, _)| *t <= Instant::now())
    }
    /// 织入体都做完了，只剩条件块。返回是否不用再等。
    pub(super) fn settled(&mut self, wakeups: &Arc<Wakeups>) -> bool {
        let (at, _) = self.settle.get_or_insert_with(|| alarm(GRACE, wakeups));
        *at <= Instant::now()
    }
}

fn alarm(after: Duration, wakeups: &Arc<Wakeups>) -> (Instant, Timer) {
    let at = Instant::now() + after;
    (at, notify_at(at, Waker::from(wakeups.clone())))
}

/// `host.replace`：检查，等人同意，排队，等到换完。丢弃返回的 Future 等于取消。
pub(super) async fn replace(
    inner: Arc<Mutex<Inner>>,
    wakeups: Arc<Wakeups>,
    by: StrandId,
    walks: Vec<u64>,
    changes: Vec<(String, String)>,
) -> Result<(), Refusal> {
    let (upgrade, images) = examine(&inner, by, &changes)?;
    carry_out(inner, wakeups, upgrade, images, None, walks).await
}

/// `host.plug`：同 [`replace`]，插入、拆出线。
pub(super) async fn plug(
    inner: Arc<Mutex<Inner>>,
    wakeups: Arc<Wakeups>,
    by: StrandId,
    from: From,
    changes: Vec<(String, String)>,
) -> Result<(), Refusal> {
    let (plug, scene, images) = plugins::examine(&inner, by, from.callers, changes)?;
    let (upgrade, images) = Locked::new(&inner).describe(by, &scene, images)?;
    carry_out(inner, wakeups, upgrade, images, Some(plug), from.walks).await
}

/// 检查过的请求：等人同意，排队，等到做完。
async fn carry_out(
    inner: Arc<Mutex<Inner>>,
    wakeups: Arc<Wakeups>,
    upgrade: Upgrade,
    images: Vec<Prepared>,
    plug: Option<Plug>,
    walks: Vec<u64>,
) -> Result<(), Refusal> {
    let approver = {
        let st = Locked::new(&inner);
        st.untangled(upgrade.targets(), &walks)?;
        st.manage.approver.clone()
    };
    let agreed = !upgrade.widens()
        || match ask(&inner, &upgrade, &images, approver) {
            Some(decision) => decision.await.unwrap_or(false),
            None => false,
        };
    let (done, result) = oneshot::channel();
    let order = Arc::new(Order {
        upgrade,
        images: Mutex::new(agreed.then_some(images)),
        done: Mutex::new(Some(done)),
        plug,
        lame: OnceLock::new(),
        walks,
        leaving: Mutex::default(),
    });
    if !agreed {
        order.finish(&mut Locked::new(&inner), &[], &[], Err(Refusal::Rejected));
        return Err(Refusal::Rejected);
    }
    let _ticket = Ticket(order.clone());
    Locked::new(&inner).manage.orders.push_back(order);
    wakeups.notify();
    result
        .await
        .unwrap_or_else(|_| Err(Refusal::Conflict("the host is removing all strands".into())))
}

/// 把请求交给能决定的人。没有人能决定时为空。
fn ask(
    inner: &Arc<Mutex<Inner>>,
    upgrade: &Upgrade,
    images: &[Prepared],
    approver: Option<Approver>,
) -> Option<oneshot::Receiver<bool>> {
    let approver = approver?;
    let (answer, decision) = oneshot::channel();
    let info = |plan: &Plan| {
        plan.native
            .as_ref()
            .map(|m| m.info.clone())
            .unwrap_or_default()
    };
    let before = {
        let st = Locked::new(inner);
        let plan = |m: &Replacement| st.strands.get(&m.old).map(|f| info(&f.plan));
        upgrade
            .members
            .iter()
            .map(|m| plan(m).unwrap_or_default())
            .collect()
    };
    approver(Approval {
        upgrade: upgrade.clone(),
        before,
        after: images.iter().map(|p| info(&p.plan)).collect(),
        answer,
    });
    Some(decision)
}

/// 不改动任何线的检查。
fn examine(
    inner: &Arc<Mutex<Inner>>,
    by: StrandId,
    changes: &[(String, String)],
) -> Result<(Upgrade, Vec<Prepared>), Refusal> {
    // 先看放行，没有放行时不透露别的情况。
    let (name, store, files) = {
        let st = Locked::new(inner);
        let boss = st.strands.get(&by).ok_or(Refusal::Denied)?;
        let mut files = Vec::with_capacity(changes.len());
        for (key, path) in changes {
            let roots: Vec<_> = st
                .manage
                .grants
                .iter()
                .filter(|g| g.strand == boss.name && g.key == *key)
                .map(|g| g.root.clone())
                .collect();
            files.push(swap::locate(&roots, path)?);
        }
        (boss.name.clone(), st.images.clone(), files)
    };
    let targets = Locked::new(inner).managed(by, changes)?;
    let mut images = Vec::with_capacity(files.len());
    for file in &files {
        images.push(swap::read(&store, file)?);
    }
    let mut st = Locked::new(inner);
    let mut members = Vec::with_capacity(images.len());
    for ((id, (key, _)), new) in targets.iter().zip(changes).zip(&images) {
        let old = st
            .strands
            .get(id)
            .ok_or_else(|| Refusal::Conflict(format!("the provider of {key} just left")))?;
        if new.header.name != old.name {
            return Err(Refusal::Image(format!(
                "the image has strand {}, not {}",
                new.header.name, old.name
            )));
        }
        v5::keep::check(old, &new.plan).map_err(Refusal::Conflict)?;
        members.push(Replacement {
            key: key.clone(),
            name: old.name.clone(),
            old: *id,
            id: *id,
            before: old.plan.digest().to_owned(),
            after: new.plan.digest().to_owned(),
            added: widened(
                (&old.needs, &old.plan),
                (&new.header.needs, &new.plan),
                false,
            ),
        });
    }
    let nodes: Vec<_> = images.iter().map(Prepared::node).collect();
    st.admit_final(&nodes, &targets.iter().copied().collect())
        .map_err(Refusal::Conflict)?;
    drop(nodes);
    st.manage.count += 1;
    let upgrade = Upgrade {
        request: st.manage.count,
        by,
        name,
        members,
        inserted: vec![],
        removed: vec![],
    };
    Ok((upgrade, images))
}

impl Inner {
    /// 把检查过的装拆写成请求。镜像重新排好，先是换上的，再是新插入的。
    fn describe(
        &mut self,
        by: StrandId,
        scene: &plugins::Scene,
        images: Vec<Prepared>,
    ) -> Result<(Upgrade, Vec<Prepared>), Refusal> {
        let gone = || Refusal::Busy;
        let name = self.strands.get(&by).ok_or_else(gone)?.name.clone();
        let mut images: Vec<_> = images.into_iter().map(Some).collect();
        let mut sorted = Vec::with_capacity(images.len());
        let mut members = Vec::with_capacity(scene.replaced.len());
        for (id, i) in &scene.replaced {
            let new = images[*i].take().unwrap();
            let old = self.strands.get(id).ok_or_else(gone)?;
            members.push(Replacement {
                key: String::new(),
                name: old.name.clone(),
                old: *id,
                id: *id,
                before: old.plan.digest().to_owned(),
                after: new.plan.digest().to_owned(),
                added: widened(
                    (&old.needs, &old.plan),
                    (&new.header.needs, &new.plan),
                    true,
                ),
            });
            sorted.push(new);
        }
        let mut inserted = Vec::with_capacity(scene.inserted.len());
        for i in &scene.inserted {
            let new = images[*i].take().unwrap();
            let nothing = Plan::default();
            inserted.push(Insertion {
                name: new.header.name.clone(),
                id: None,
                image: new.plan.digest().to_owned(),
                added: widened((&[], &nothing), (&new.header.needs, &new.plan), true),
            });
            sorted.push(new);
        }
        let mut removed = Vec::with_capacity(scene.retired.len());
        for id in &scene.retired {
            removed.push(Removal {
                name: self.strands.get(id).ok_or_else(gone)?.name.clone(),
                old: *id,
                id: Some(*id),
            });
        }
        self.manage.count += 1;
        let upgrade = Upgrade {
            request: self.manage.count,
            by,
            name,
            members,
            inserted,
            removed,
        };
        Ok((upgrade, sorted))
    }

    /// 旧版本已经装回去。它也可能要等一会儿才激活，主控线拿到结果就会去用它，所以激活了再报告。
    pub(super) fn restore(
        &mut self,
        order: Arc<Order>,
        now: Vec<StrandId>,
        tried: Vec<StrandId>,
        reason: String,
        wakeups: &Arc<Wakeups>,
    ) {
        let limits = Limits::new(Some(self.manage.limit), wakeups);
        let lame = order.lame.get().cloned().unwrap_or_default();
        let lame = order
            .targets()
            .zip(&now)
            .filter(|(old, _)| lame.contains(old));
        let lame = lame.map(|(_, id)| *id).collect();
        self.manage.restoring.push(Restoring {
            order,
            now,
            tried,
            lame,
            reason,
            limits,
        });
    }

    /// 在静止点报告已经退回好的请求。
    pub(super) fn report_restored(&mut self) {
        let mut waiting = vec![];
        for r in std::mem::take(&mut self.manage.restoring) {
            let state = |id: &StrandId| self.strands.get(id).map(|f| f.state);
            let loading = r.now.iter().any(|id| state(id) == Some(State::Loading));
            if loading && !r.limits.expired() {
                waiting.push(r);
                continue;
            }
            let mut msg = r.reason;
            let upgrade = &r.order.upgrade;
            let members = upgrade
                .members
                .iter()
                .map(|m| ("the old version of ", &m.name));
            let names = members.chain(upgrade.removed.iter().map(|m| ("", &m.name)));
            let down = |id| state(id) != Some(State::Active) && !r.lame.contains(id);
            if let Some((what, name)) = names.zip(&r.now).find_map(|(m, id)| down(id).then_some(m))
            {
                msg += &format!("; {what}{name} could not be activated again");
            }
            r.order
                .finish(self, &r.tried, &r.now, Err(Refusal::Failed(msg)));
        }
        self.manage.restoring = waiting;
    }

    /// 主控线要换的各根线。有一根不能换就给出原因。
    fn managed(
        &self,
        by: StrandId,
        changes: &[(String, String)],
    ) -> Result<Vec<StrandId>, Refusal> {
        let conflict = |msg: String| Err(Refusal::Conflict(msg));
        let boss = self.strands.get(&by).ok_or(Refusal::Denied)?;
        let mut targets = Vec::with_capacity(changes.len());
        for (key, _) in changes {
            match boss.needs.iter().find(|n| n.key == *key) {
                None => return conflict(format!("there is no interface dependency named {key}")),
                Some(n) if !n.optional => {
                    return conflict(format!("{key} is a required dependency; replacing it would stop the controlling strand"))
                }
                _ => {}
            }
            let Some(id) = self.provider_of(key, by) else {
                if self.swapping(key) {
                    return Err(Refusal::Busy);
                }
                return conflict(format!("no strand provides {key} now"));
            };
            if self.manage.awaited(id) {
                return Err(Refusal::Busy);
            }
            let native = self.strands[&id].plan.native.as_ref();
            if native.is_some_and(|m| m.proxy.is_some()) {
                return conflict(format!(
                    "{key} is provided by a remote proxy and cannot be replaced"
                ));
            }
            if targets.contains(&id) {
                return conflict(format!(
                    "{key} and another dependency are provided by the same strand"
                ));
            }
            targets.push(id);
        }
        match self.leans_on(by, &targets) {
            Some(via) => conflict(format!("the controlling strand depends on the strand to be replaced through {via}, so it would stop too")),
            None => Ok(targets),
        }
    }

    /// 提供这个键的线是不是正在换，一会儿就回来。
    pub(super) fn swapping(&self, key: &str) -> bool {
        let gives = |list: &[Give]| list.iter().any(|g| g.key == key);
        let woven = |id: &StrandId| self.strands.get(id).is_some_and(|f| gives(&f.gives));
        self.replacing.iter().any(|m| gives(&m.gives))
            || self.txns.iter().any(|t| {
                // 退回时有一刻新旧都不在表里，只有事务还留着旧的。
                t.fallbacks.values().any(|p| gives(&p.header.gives)) || t.members.iter().any(woven)
            })
            || self
                .manage
                .restoring
                .iter()
                .any(|r| r.now.iter().any(woven))
    }

    /// 沿必需依赖找，返回直接依赖目标的那根线。
    pub(super) fn leans_on(&self, from: StrandId, targets: &[StrandId]) -> Option<String> {
        let mut seen = HashSet::new();
        let mut queue = vec![from];
        while let Some(id) = queue.pop() {
            let Some(f) = self.strands.get(&id).filter(|_| seen.insert(id)) else {
                continue;
            };
            let view = f.committed.iter().flat_map(|c| c.values());
            for provider in view {
                if targets.contains(provider) {
                    return Some(f.name.clone());
                }
                queue.push(*provider);
            }
        }
        None
    }
}

/// 新版本多要的权限。分不清是不是变多时按变多算。
/// `plug` 表示插入、更换插件（types.md 8.8）：要人放行的文件夹、程序也算，普通的依赖不算。
fn widened(old: (&[Need], &Plan), new: (&[Need], &Plan), plug: bool) -> Vec<String> {
    let mut added = vec![];
    for n in new.0 {
        let same = |o: &&Need| {
            o.key == n.key && o.iface.name == n.iface.name && o.iface.major == n.iface.major
        };
        if old.0.iter().any(|o| same(&o)) {
            continue;
        }
        let what = format!("{} ({}@{})", n.key, n.iface.name, n.iface.major);
        if !plug && !v5::allowed::user_given(&n.iface) {
            added.push(format!("new dependency {what}"));
        }
        if let Some(noun) = v5::allowed::granted_noun(&n.iface).filter(|_| plug) {
            added.push(format!("use {noun} {what}"));
        }
    }
    let empty = v5::ImageInfo::default();
    let info = |plan: &'_ Plan| plan.native.clone();
    let (a, b) = (info(old.1), info(new.1));
    let a = a.as_ref().map_or(&empty, |m| &m.info);
    let b = b.as_ref().map_or(&empty, |m| &m.info);
    for net in b
        .nets
        .iter()
        .filter(|n| !a.nets.iter().any(|o| covers(o, n)))
    {
        added.push(format!("connect to {net}"));
    }
    for key in b.keys.iter().filter(|k| !a.keys.contains(k)) {
        added.push(format!("use key {key}"));
    }
    for addr in b.listens.keys().filter(|k| !a.listens.contains_key(*k)) {
        added.push(format!("listen on {addr}"));
    }
    let known: HashSet<_> = old.1.membranes.iter().filter_map(|m| m.shared()).collect();
    for name in new.1.membranes.iter().filter_map(|m| m.shared()) {
        if !known.contains(name) {
            added.push(format!("shared memory {name}"));
        }
    }
    for (field, b) in new.1.shared.iter().filter(|(_, b)| b.writes()) {
        let held = |o: &Arc<membrane::Binding>| {
            let (o, n) = (o.range(), b.range());
            o.start <= n.start && n.end <= o.end
        };
        let same = |o: &&Arc<membrane::Binding>| {
            o.writes() && o.source().name() == b.source().name() && held(o)
        };
        if !old.1.shared.values().any(|o| same(&o)) {
            added.push(format!(
                "write {field} in shared memory {}",
                b.source().name()
            ));
        }
    }
    added
}

/// 联网模式 `wide` 是否包含 `narrow`（net.md 第 3 节）。
fn covers(wide: &str, narrow: &str) -> bool {
    fn split(p: &str) -> (&str, Option<&str>) {
        match p.rsplit_once(':') {
            Some((host, port)) if !port.contains(']') => (host, Some(port)),
            _ => (p, None),
        }
    }
    if wide == "*" || wide == narrow {
        return true;
    }
    let ((host, port), (inner, narrow)) = (split(wide), split(narrow));
    let within = match host.strip_prefix("*.") {
        // `*.a.com` 不包含 `a.com` 本身。
        // 域名模式不匹配 IP 地址。
        Some(_) if inner.parse::<std::net::IpAddr>().is_ok() => false,
        Some(suffix) => {
            let name = inner.strip_prefix("*.").unwrap_or(inner);
            inner.eq_ignore_ascii_case(host)
                || name
                    .to_ascii_lowercase()
                    .strip_suffix(&suffix.to_ascii_lowercase())
                    .is_some_and(|head| head.len() > 1 && head.ends_with('.'))
        }
        None => inner.eq_ignore_ascii_case(host),
    };
    within && (port.is_none() || port == narrow)
}

impl Runtime {
    /// 放行：名叫 `strand` 的主控线可以把提供 `key` 的线换成 `dir` 里的镜像。默认不放行，可以多次调用。
    /// 织入镜像等于运行其中的任意机器码，目录的写权限要和宿主程序一样管好。
    pub fn allow_manage(&mut self, strand: &str, key: &str, dir: &Path) -> Result<(), String> {
        if strand.is_empty() || key.is_empty() {
            return Err(
                "a grant needs the full name of the controlling strand and the dependency name"
                    .into(),
            );
        }
        let root = self.replacement_root(dir)?;
        self.st().manage.grants.push(Grant {
            strand: strand.into(),
            key: key.into(),
            root,
        });
        Ok(())
    }

    /// 新版本要的权限变多时由谁决定。没有设置时一律拒绝。
    /// 回调在工作线程上执行，应当把请求交出去就返回，等人决定以后再答复。
    pub fn approve_with(&mut self, ask: impl Fn(Approval) + Send + Sync + 'static) {
        self.st().manage.approver = Some(Arc::new(ask));
    }

    /// 主控线换上的新版本超过这么久没有激活就退回，默认 30 秒。
    pub fn set_replace_timeout(&mut self, limit: Duration) {
        self.st().manage.limit = limit;
    }

    /// 换成新版本，按线的全名对应，要么都换要么都不换。没有同名的线就织入，别的线保持原样。
    /// 等到换完或者退回才返回，成功时是各镜像的新编号。新版本超过 [`Runtime::set_replace_timeout`] 没有激活就退回。
    pub fn update(&self, images: &[PathBuf]) -> Result<Vec<StrandId>, String> {
        let outcome = Outcome::default();
        let unsettled = |st: &Inner| {
            let mine = |t: &Txn| matches!(&t.origin, Origin::Update(o) if Arc::ptr_eq(o, &outcome));
            outcome.get().is_none() && st.txns.iter().any(mine)
        };
        let mut names = HashSet::new();
        let mut ready = Vec::with_capacity(images.len());
        for image in images {
            let new = self.images.prepare(image, Arc::default())?;
            let name = &new.header.name;
            if !names.insert(name.clone()) {
                return Err(format!("two images both have strand {name}"));
            }
            ready.push(new);
        }
        let _leaving = self.await_walks(|st| {
            let all = st.strands.iter();
            let old = all.filter(|(_, f)| names.contains(&f.name));
            old.map(|(id, _)| *id).collect()
        });
        {
            // 先等 HTTP 请求做完，再替换端口后面的线。
            let _route = self.gateway.drain();
            let _orch = self.orch.lock();
            let mut staged = Vec::with_capacity(ready.len());
            let mut removed = HashSet::new();
            for new in ready {
                let name = &new.header.name;
                let st = self.st();
                let mut same = st
                    .strands
                    .iter()
                    .filter(|(_, f)| f.name == *name && !f.retired)
                    .map(|(id, _)| *id);
                let old = same.next();
                if same.next().is_some() {
                    return Err(format!("more than one strand is named {name}, so it is not clear which one to replace"));
                }
                let native = old.and_then(|id| st.strands[&id].plan.native.as_ref());
                if native.is_some_and(|m| m.proxy.is_some()) {
                    return Err(format!("{name} is a remote proxy and cannot be replaced"));
                }
                removed.extend(old);
                staged.push(Staged {
                    old,
                    new: Some(new),
                });
            }
            let applied = self.apply(staged, removed, Origin::Update(outcome.clone()));
            if let (Err(e), None, false) = (applied, outcome.get(), unsettled(&self.st())) {
                return Err(e);
            }
        }
        while !self.run_until(Duration::from_secs(1), |rt| !unsettled(&rt.st())) {}
        match outcome.get() {
            Some(result) => result.clone(),
            None => Err("the host is removing all strands".into()),
        }
    }

    /// 执行排队的替换。调用方没有持有编排锁。返回还有没有请求要等下一次推进。
    pub(super) fn replace_ready(&self) {
        let mut later = VecDeque::new();
        loop {
            let Some(order) = self.st().manage.orders.pop_front() else {
                break;
            };
            if !self.replace_now(&order) {
                later.push_back(order);
            }
            self.advance(true);
        }
        let mut st = self.st();
        later.append(&mut st.manage.orders);
        st.manage.orders = later;
    }
}

impl Inner {
    /// 没有谁还在遍历要停下的线。有的话登记一次，做完时会再来。
    fn unwalked(&mut self, order: &Order) -> Result<bool, Refusal> {
        let waker = Waker::from(self.images.membranes.wakeups().clone());
        let mut slot = order.leaving.lock().unwrap();
        if slot.is_none() {
            self.untangled(order.targets(), &order.walks)?;
        }
        let new = || self.depart(order.targets(), order.walks.clone());
        Ok(slot.get_or_insert_with(new).clear(&waker))
    }
}

impl Runtime {
    /// 返回 false 表示这次还不能换。
    fn replace_now(&self, order: &Arc<Order>) -> bool {
        {
            let mut st = self.st();
            if !order.pending() {
                return true;
            }
            match st.unwalked(order) {
                Ok(true) => {}
                Ok(false) => return false,
                Err(refusal) => {
                    order.finish(&mut st, &[], &[], Err(refusal));
                    return true;
                }
            }
        }
        // 先等 HTTP 请求做完。等的时候发起方可能已经取消。只插入新线时，正在运行的都不停，不用等。
        let _route = order.targets().next().map(|_| self.gateway.drain());
        let _orch = self.orch.lock();
        let wanted = |f: &Strand| f.state == State::Active && !f.retired && f.faulted.is_none();
        let running = |st: &Inner, id: StrandId| st.strands.get(&id).is_some_and(wanted);
        let managed = order.plug.is_none();
        {
            let mut st = self.st();
            if !order.pending() {
                return true;
            }
            if let Some(gone) = order
                .upgrade
                .members
                .iter()
                .find(|m| managed && !running(&st, m.old))
            {
                let msg = format!("{} stopped or was replaced during the wait", gone.name);
                order.finish(&mut st, &[], &[], Err(Refusal::Conflict(msg)));
                return true;
            }
            if managed
                && st
                    .txns
                    .iter()
                    .any(|t| order.targets().any(|id| t.members.contains(&id)))
            {
                return false;
            }
        }
        let ready = |id| !managed && !running(&self.st(), id) || self.fire_own(id, wanted);
        if !order.targets().all(ready) {
            return false;
        }
        let images = {
            let mut st = self.st();
            if let Err(refusal) = st.still_fits(order) {
                order.finish(&mut st, &[], &[], Err(refusal));
                return true;
            }
            let lame = order.targets().filter(|id| !running(&st, *id)).collect();
            let _ = order.lame.set(lame);
            order.images.lock().unwrap().take()
        };
        let Some(images) = images else {
            return true;
        };
        let mut images = images.into_iter();
        let mut staged: Vec<_> = order
            .targets()
            .take(order.upgrade.members.len())
            .map(|old| Staged {
                old: Some(old),
                new: images.next(),
            })
            .collect();
        staged.extend(images.map(|new| Staged {
            old: None,
            new: Some(new),
        }));
        let removed = order.upgrade.removed.iter();
        staged.extend(removed.map(|r| Staged {
            old: Some(r.old),
            new: None,
        }));
        let removed = order.targets().collect();
        // 退回时自己会报告，这里只剩重新预检没有通过、什么都没动的情况。
        if let Err(msg) = self.apply(staged, removed, Origin::Managed(order.clone())) {
            let mut st = self.st();
            if !st.underway(order) {
                order.finish(&mut st, &[], &[], Err(Refusal::Conflict(msg)));
            }
        }
        true
    }
}

impl Inner {
    /// 等人同意、等 HTTP 请求做完的时候，情况可能变了，动手以前按现在的样子再看一遍。
    fn still_fits(&self, order: &Order) -> Result<(), Refusal> {
        let images = order.images.lock().unwrap();
        let (Some(plug), Some(images)) = (&order.plug, &*images) else {
            return Ok(());
        };
        let upgrade = &order.upgrade;
        let place = |p: &Prepared| p.plan.native.as_ref().map(|m| m.info.path.clone());
        let permitted = |p: PathBuf| self.manage.plugins.permits(&upgrade.name, &p);
        if !images.iter().filter_map(place).all(permitted) {
            return Err(Refusal::Denied);
        }
        let scene = self.arrange(plug, &images.iter().collect::<Vec<_>>())?;
        let targets = scene.replaced.iter().map(|(id, _)| *id);
        match targets.chain(scene.retired).eq(order.targets()) {
            true => Ok(()),
            false => Err(Refusal::Busy),
        }
    }

    /// 已经动手，结果还没有出来。
    fn underway(&self, order: &Arc<Order>) -> bool {
        let mine = |t: &Txn| matches!(&t.origin, Origin::Managed(o) if Arc::ptr_eq(o, order));
        let mut restoring = self.manage.restoring.iter();
        self.txns.iter().any(mine) || restoring.any(|r| Arc::ptr_eq(&r.order, order))
    }
}
