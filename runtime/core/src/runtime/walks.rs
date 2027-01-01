//! 一种接口对应几根线（types.md 9.6，xir.md 7.9）：谁正在遍历哪些线。
//!
//! 名单里的线等遍历做完才能停下。要停下线的请求先在这里登记，新的遍历不再列出这些线，
//! 然后等已经开始的做完再动手，等的时候不占着编排。
use super::*;
use std::task::Waker;
use swap::Refusal;

/// 写了 `many` 的端口。它们不参加普通的配对，所以不放进 [`Header`]。
#[derive(Default)]
pub(crate) struct Ports {
    pub(super) needs: Vec<Need>,
    pub(super) gives: Vec<Give>,
    /// 镜像的提供表里，依次哪些写了 `many`。
    pub(super) order: Vec<bool>,
}

#[derive(Default)]
struct Table {
    count: u64,
    active: BTreeMap<u64, Active>,
    leaving: BTreeMap<u64, Departure>,
    /// 有遍历做完时叫醒。
    waiting: Vec<Waker>,
}
struct Active {
    walker: StrandId,
    list: Arc<[StrandId]>,
}
/// 一次要停下线的请求。
struct Departure {
    set: HashSet<StrandId>,
    /// 发起它的调用外面，正在进行的各次遍历。
    chain: Vec<u64>,
}

impl Table {
    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }
    /// 挡着这些线停下的遍历。遍历的线自己也要停下时不算，它的调用会被取消。
    fn blocking<'a>(
        &'a self,
        set: &'a HashSet<StrandId>,
    ) -> impl Iterator<Item = (u64, &'a Active)> {
        let listed = |a: &Active| a.list.iter().any(|id| set.contains(id));
        let hits = self.active.iter();
        hits.filter(move |(_, a)| !set.contains(&a.walker) && listed(a))
            .map(|(serial, a)| (*serial, a))
    }
    /// 停下 `set` 要等的遍历里，有没有哪一次正在等 `chain` 里发起的请求。返回那一次。
    fn tangled(&self, set: &HashSet<StrandId>, chain: &[u64]) -> Option<u64> {
        let mut seen = HashSet::new();
        let mut queue = vec![set];
        while let Some(set) = queue.pop() {
            for (serial, _) in self.blocking(set) {
                if chain.contains(&serial) {
                    return Some(serial);
                }
                for (n, other) in &self.leaving {
                    if other.chain.contains(&serial) && seen.insert(*n) {
                        queue.push(&other.set);
                    }
                }
            }
        }
        None
    }
    fn watch(&mut self, waker: &Waker) {
        if !self.waiting.iter().any(|w| w.will_wake(waker)) {
            self.waiting.push(waker.clone())
        }
    }
}

/// 用自己的锁。放掉一次遍历、一次请求时不用拿 [`Inner`] 的锁。
#[derive(Clone, Default)]
pub(super) struct Walks(Arc<Mutex<Table>>);

/// 一次正在进行的遍历，丢掉就是做完。
pub(super) struct Walk {
    walks: Walks,
    serial: u64,
    list: Arc<[StrandId]>,
    next: usize,
}
impl Walk {
    pub(super) fn entry(&self, port: usize) -> Entry {
        Entry {
            serial: self.serial,
            port,
            list: self.list.clone(),
        }
    }
    /// 名单里的下一根。
    pub(super) fn advance(&mut self) -> Option<StrandId> {
        let id = self.list.get(self.next).copied();
        self.next += 1;
        id
    }
}
impl Drop for Walk {
    fn drop(&mut self) {
        let mut table = self.walks.0.lock().unwrap();
        table.active.remove(&self.serial);
        let waiting = std::mem::take(&mut table.waiting);
        drop(table);
        waiting.into_iter().for_each(Waker::wake);
    }
}

/// 一次激活调用过名单里的哪些线。返回值里的字符串常量指向对方的镜像，断线的线不等遍历就会拆出，
/// 所以激活用完以前，这些镜像不解除映射。`pay` 和分支和它共用一份。
#[derive(Clone, Default)]
pub(super) struct Loans(Arc<Mutex<BTreeMap<StrandId, Loan>>>);
struct Loan {
    lease: Option<Arc<()>>,
    wakeups: Arc<Wakeups>,
}
impl Loans {
    pub(super) fn hold(&self, st: &Inner, id: StrandId) {
        let mut held = self.0.lock().unwrap();
        held.entry(id).or_insert_with(|| Loan {
            lease: Some(st.strands[&id].lineage.lease.clone()),
            wakeups: st.images.membranes.wakeups().clone(),
        });
    }
    pub(super) fn clear(&self) {
        let held = std::mem::take(&mut *self.0.lock().unwrap());
        drop(held)
    }
}
impl Drop for Loan {
    fn drop(&mut self) {
        // 对方可能已经拆出，正等着解除映射。
        self.lease.take();
        self.wakeups.notify()
    }
}

/// 记在调用链上的一次遍历，里层的调用用它找回名单。
pub(super) struct Entry {
    pub(super) serial: u64,
    port: usize,
    list: Arc<[StrandId]>,
}
impl Entry {
    pub(super) fn covers(&self, port: usize, who: StrandId) -> bool {
        self.port == port && self.list.contains(&who)
    }
}

/// 要停下的线已经登记。丢掉以前，新的遍历不列出它们。
pub(super) struct Departing {
    walks: Walks,
    serial: u64,
}
impl Departing {
    /// 没有遍历挡着了。有的话，做完一次就叫醒 `waker`。
    pub(super) fn clear(&self, waker: &Waker) -> bool {
        let mut table = self.walks.0.lock().unwrap();
        let set = &table.leaving[&self.serial].set;
        if table.blocking(set).next().is_none() {
            return true;
        }
        table.watch(waker);
        false
    }
}
impl Drop for Departing {
    fn drop(&mut self) {
        self.walks.0.lock().unwrap().leaving.remove(&self.serial);
    }
}

impl Inner {
    /// 停下 `targets` 时一起停下的线，包括它们自己。
    fn falls(&self, targets: impl IntoIterator<Item = StrandId>) -> HashSet<StrandId> {
        let mut set: HashSet<_> = targets.into_iter().collect();
        loop {
            let leans = |f: &Strand| {
                let mut view = f.committed.iter().flat_map(|c| c.values());
                view.any(|p| set.contains(p))
            };
            let more: Vec<_> = (self.strands.iter())
                .filter(|(id, f)| !set.contains(id) && leans(f))
                .map(|(id, _)| *id)
                .collect();
            if more.is_empty() {
                // 已经断线、没有激活的不用等。
                let up = |id: &StrandId| self.strands.get(id).is_some_and(Strand::up);
                set.retain(up);
                return set;
            }
            set.extend(more);
        }
    }

    /// 登记要停下的线。`chain` 是发起请求的调用外面正在进行的遍历。
    pub(super) fn depart(
        &self,
        targets: impl IntoIterator<Item = StrandId>,
        chain: Vec<u64>,
    ) -> Departing {
        let set = self.falls(targets);
        let mut table = self.walks.0.lock().unwrap();
        let serial = table.next();
        table.leaving.insert(serial, Departure { set, chain });
        drop(table);
        Departing {
            walks: self.walks.clone(),
            serial,
        }
    }

    /// 要停下的线正被发起请求的调用遍历着，等下去就是互相等。
    pub(super) fn untangled(
        &self,
        targets: impl IntoIterator<Item = StrandId>,
        chain: &[u64],
    ) -> Result<(), Refusal> {
        if chain.is_empty() {
            return Ok(());
        }
        let set = self.falls(targets);
        let table = self.walks.0.lock().unwrap();
        let Some(serial) = table.tangled(&set, chain) else {
            return Ok(());
        };
        let Active { walker, list } = &table.active[&serial];
        let hit = list.iter().find(|id| set.contains(id));
        let walker = self.name(*walker);
        Err(Refusal::Conflict(match hit {
            Some(id) => format!(
                "{walker} is walking over {}, and this call came from that walk; wait until it is done",
                self.name(*id)
            ),
            None => format!("a strand that {walker} is walking over waits for this call; wait until it is done"),
        }))
    }

    /// 要停下的线还被别的线遍历着。遍历它的线自己也要停下时不用等，先取消它的调用。
    pub(super) fn walked(&self, id: StrandId) -> bool {
        let set = HashSet::from([id]);
        let walkers: Vec<_> = {
            let mut table = self.walks.0.lock().unwrap();
            let walkers: Vec<_> = table.blocking(&set).map(|(_, a)| a.walker).collect();
            if walkers.is_empty() {
                return false;
            }
            let wakeups = self.images.membranes.wakeups();
            table.watch(&Waker::from(wakeups.clone()));
            walkers
        };
        self.strands[&id].up() && walkers.into_iter().any(|w| self.stays(w))
    }

    /// 正在运行，也不打算停下。
    fn stays(&self, id: StrandId) -> bool {
        self.strands.get(&id).is_some_and(|f| {
            matches!(f.state, State::Active | State::Loading)
                && self.target(id).as_ref() == f.committed.as_ref()
        })
    }

    /// 开始一次遍历：`port` 是 `by` 的依赖序号。
    pub(super) fn walk(&mut self, by: StrandId, port: usize) -> Result<Walk, String> {
        let spec = self.strands[&by]
            .plan
            .native
            .clone()
            .ok_or("the strand has no image")?;
        let need = spec
            .many(port)
            .ok_or("this dependency is not declared with `many`")?;
        let mut list = vec![];
        let mut odd = vec![];
        for (id, f) in self.strands.iter().filter(|(id, _)| **id != by) {
            let Some(give) = f.plan.native.as_ref().and_then(|m| m.gives_many(need)) else {
                continue;
            };
            if !f.up() || !self.stays(*id) {
                continue;
            }
            match iface::accepts(&give.iface, &need.iface) {
                Ok(()) => list.push((f.lineage.root(*id), *id)),
                Err(why) => odd.push((
                    *id,
                    format!("{} cannot be given to {}: {why}", f.name, need.key),
                )),
            }
        }
        // 换过版本的，位置还是第一次插入时的。
        list.sort_unstable();
        for (id, msg) in odd {
            if self.mismatched.insert((by, id)) {
                let name = self.name(by);
                self.events.push(Event::Log { id: by, name, msg });
            }
        }
        let mut table = self.walks.0.lock().unwrap();
        let serial = table.next();
        let leaving = |id: &StrandId| table.leaving.values().any(|d| d.set.contains(id));
        let list = list.into_iter().map(|(_, id)| id);
        let list: Arc<[_]> = list.filter(|id| !leaving(id)).collect();
        let active = Active {
            walker: by,
            list: list.clone(),
        };
        table.active.insert(serial, active);
        drop(table);
        Ok(Walk {
            walks: self.walks.clone(),
            serial,
            list,
            next: 0,
        })
    }
}

impl Strand {
    /// 在运行，没有断线。
    pub(super) fn up(&self) -> bool {
        self.state == State::Active && self.faulted.is_none()
    }
}

impl Runtime {
    /// 宿主要停下这些线以前，等遍历它们的线做完这一次。等的时候照常推进编排，
    /// 那次遍历可能正要它来做一件事。
    pub(super) fn await_walks(&self, targets: impl FnOnce(&Inner) -> Vec<StrandId>) -> Departing {
        let leaving = {
            let st = self.st();
            let targets = targets(&st);
            st.depart(targets, vec![])
        };
        if self.orch.held() {
            return leaving;
        }
        if self.clock.is_virtual() {
            self.clock
                .block_on(std::future::poll_fn(|cx| match leaving.clear(cx.waker()) {
                    true => std::task::Poll::Ready(()),
                    false => std::task::Poll::Pending,
                }));
            return leaving;
        }
        let waker = Waker::from(self.wakeups.clone());
        loop {
            let seen = self.wakeups.epoch();
            if leaving.clear(&waker) {
                return leaving;
            }
            self.settle();
            self.wakeups.wait(seen, Duration::from_secs(1));
        }
    }
}
