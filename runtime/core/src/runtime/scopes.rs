//! 宿主调用、条件作用域与静止点。所有回调和撤销都在内部状态锁外执行。
use super::*;
use crate::plan::ScopeBody;
use std::sync::{atomic::AtomicBool, Weak};
use std::task::{Poll, Wake, Waker};
use x_execution::OwnedTurn;

// 每一步有独立的唤醒对象。过期的 Waker 无法将新帧标记为就绪。
struct Signal {
    ready: AtomicBool,
    wakeups: Weak<Wakeups>,
}

impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if !self.ready.swap(true, Ordering::Release) {
            if let Some(wakeups) = self.wakeups.upgrade() {
                wakeups.notify();
            }
        }
    }
}

pub(super) struct Running {
    index: usize,
    body: ScopeBody,
    signal: Arc<Signal>,
    _turn: Option<OwnedTurn>,
    temporary: Owner,
    _reader: x_execution::ReadGuard,
}

impl Inner {
    pub(super) fn next_exit(&self) -> Option<Step> {
        for (&id, f) in &self.strands {
            if f.state != State::Active {
                continue;
            }
            // 在途调用可能阻塞在另一个挂起的必需端口上。先让编排线程推进该端口，
            // 避免退出时等本线的队列，反过来把提供方的恢复也卡住。
            if f.running.is_none()
                && f.calls.is_busy()
                && !self.available(f.committed.as_ref().unwrap().values())
            {
                continue;
            }
            // 路径按深度排列。外层失效时，所有带该前缀的内层先退出。
            for (&index, ids) in f.bindings.iter().rev() {
                let path = &f.plan.during[index].path;
                if path
                    .iter()
                    .zip(ids)
                    .any(|(k, p)| self.resolve(id, k) != Some(*p))
                {
                    return Some(Step::Exit(id, index));
                }
            }
        }
        None
    }

    // 编排线程不能同步调用一个正在等它推进的提供方。
    pub(super) fn available<'a>(&self, ids: impl IntoIterator<Item = &'a StrandId>) -> bool {
        // 膜没有要执行的代码，总是可用。
        ids.into_iter()
            .all(|id| self.strands.get(id).is_none_or(|f| f.running.is_none()))
    }

    // 区分条件尚未满足和条件已满足、但提供方还没交还执行权这两种情况。
    pub(super) fn unbound(&self, id: StrandId, f: &Strand) -> Option<(usize, Vec<StrandId>)> {
        f.plan
            .during
            .iter()
            .enumerate()
            .filter(|(index, _)| !f.bindings.contains_key(index))
            .find_map(|(index, scope)| {
                let ids = scope
                    .path
                    .iter()
                    .map(|k| self.resolve(id, k))
                    .collect::<Option<_>>()?;
                Some((index, ids))
            })
    }

    pub(super) fn next_entry(&self) -> Option<Step> {
        for (&id, f) in &self.strands {
            if f.state != State::Active
                || f.plan.during.is_empty()
                || !self.available(f.committed.as_ref().unwrap().values())
            {
                continue;
            }
            if let Some(running) = &f.running {
                if running.signal.ready.load(Ordering::Acquire)
                    && self.available(&f.bindings[&running.index])
                {
                    return Some(Step::Resume(id));
                }
                continue;
            }
            if let Some((index, ids)) = self.unbound(id, f) {
                if self.available(&ids) {
                    return Some(Step::Enter(id, index, ids));
                }
            }
        }
        None
    }

    fn next_fire(&self, idle: &Waker) -> Option<(u64, StrandId)> {
        if !self.txns.is_empty() {
            return None;
        }
        let first = self
            .strands
            .iter()
            .filter(|(_, f)| f.state == State::Active)
            .filter_map(|(&id, f)| Some((*f.quiet.first_key_value()?.0, id)))
            .min()?;
        if self.strands.values().any(|f| {
            matches!(f.state, State::Loading | State::Unloading)
                || (f.state == State::Active
                    && (!f.calls.is_open() || f.calls.busy_or_notify(idle)))
        }) {
            return None;
        }
        Some(first)
    }
}

impl Runtime {
    /// 调用者持有激活期的执行权，或尚未发布该线。
    pub(super) fn run_context<T, E>(
        &self,
        id: StrandId,
        providers: &[StrandId],
        scope: Option<usize>,
        body: impl FnOnce(&mut Context<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.run_context_in(
            id,
            providers,
            scope,
            &mut Owner::new(self.live_region_bytes.counter()),
            body,
        )
    }

    fn run_context_in<T, E>(
        &self,
        id: StrandId,
        providers: &[StrandId],
        scope: Option<usize>,
        temporary: &mut Owner,
        body: impl FnOnce(&mut Context<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let (plan, memory, ports, weaving) = {
            let inner = self.st();
            let f = &inner.strands[&id];
            let mut ports = BTreeMap::new();
            let mut bind = |key: &String, &provider: &StrandId| {
                let Some(target) = inner.strands.get(&provider) else {
                    return;
                };
                ports.insert(
                    key.clone(),
                    crate::Provider {
                        id: provider,
                        caller: f.calls.clone(),
                        calls: target.calls.clone(),
                    },
                );
            };
            if let Some(view) = &f.committed {
                for need in f.needs.iter().filter(|n| !n.optional) {
                    if let Some(p) = view.get(&need.key) {
                        bind(&need.key, p)
                    }
                }
            }
            if let Some(index) = scope {
                for (key, provider) in f.plan.during[index].path.iter().zip(providers) {
                    bind(key, provider);
                }
            }
            (
                f.plan.clone(),
                f.memory.clone(),
                ports,
                scope.is_some() || f.state == State::Loading,
            )
        };
        // 账本由 Inner 持有，漂移通知不能反过来延长 Inner 的生命。
        let weak = Arc::downgrade(&self.inner);
        let drift = Arc::new(move |field| {
            if let Some(inner) = weak.upgrade() {
                Locked::new(&inner).events.push(Event::Drift { id, field });
            }
        });
        let mut effects = Effects::default();
        let mut failure = None;
        let result = body(&mut Context {
            id,
            providers,
            effects: &mut effects,
            plan: &plan,
            drift,
            memory: &mut memory.lock().unwrap(),
            temporary,
            weaving,
            ports: &ports,
            failure: &mut failure,
        });
        if weaving && effects.has_deferred() {
            failure.get_or_insert_with(|| {
                "`fire` and `reweave` are not allowed in the strand body and `during`".into()
            });
        }
        if let Some(detail) = failure {
            self.fail_host(id, detail);
        } else if result.is_ok() && !effects.is_empty() {
            let mut inner = self.st();
            let f = inner.strands.get_mut(&id).unwrap();
            f.settle_ledger(&mut effects, &self.wakeups);
            let acc = &mut f.acc;
            // v6 的 during 挂起时工具也能登记效应，作用域的撤销点未必还在栈顶。
            let prior = scope.and_then(|index| {
                acc.iter_mut().rev().find_map(|inv| match inv {
                    Inverse::Host {
                        scope: Some(i),
                        effects,
                    } if *i == index => Some(effects),
                    _ => None,
                })
            });
            if let Some(previous) = prior {
                previous.append(effects)
            } else {
                acc.push(Inverse::Host { scope, effects })
            }
        }
        result
    }

    pub(super) fn fail_host(&self, id: StrandId, detail: String) {
        let mut inner = self.st();
        let f = inner.strands.get_mut(&id).unwrap();
        if f.faulted.is_none() {
            f.callbacks.close();
            f.calls.close();
            f.faulted = Some(detail.clone());
            let name = f.name.clone();
            inner.events.push(Event::Fault {
                id,
                name,
                detail,
                at: None,
            });
        }
    }

    pub(super) fn enter_scope(&self, id: StrandId, index: usize, providers: Vec<StrandId>) {
        let (calls, scope, asynchronous, memory) = {
            let inner = self.st();
            let f = &inner.strands[&id];
            (
                f.calls.clone(),
                f.plan.during[index].clone(),
                f.plan
                    .native
                    .as_ref()
                    .is_some_and(|m| m.info.abi_version == x_abi::v6::VERSION),
                f.memory.clone(),
            )
        };
        let plan = self.st().strands[&id].plan.clone();
        if let Err(msg) = plan
            .membranes
            .iter()
            .filter(|m| scope.path.contains(&m.key))
            .try_for_each(membrane::Port::check)
        {
            self.fail_host(id, msg);
            return;
        }
        let turn = if asynchronous {
            None
        } else if let Ok(turn) = calls.enter_owned() {
            Some(turn)
        } else {
            self.fail_host(id, "`during` cannot enter the call queue".into());
            return;
        };
        let body = (scope.start)();
        {
            let mut inner = self.st();
            let f = inner.strands.get_mut(&id).unwrap();
            f.bindings.insert(index, providers);
            f.acc.push(Inverse::Host {
                scope: Some(index),
                effects: Effects::default(),
            });
            inner.events.push(Event::During {
                id,
                path: scope.path,
                entered: true,
            });
        }
        let reader = memory.lock().unwrap().activation();
        self.poll_scope(
            id,
            Running {
                index,
                body,
                _turn: turn,
                temporary: Owner::new(self.live_region_bytes.counter()),
                _reader: reader,
                signal: Arc::new(Signal {
                    ready: AtomicBool::new(false),
                    wakeups: Arc::downgrade(&self.wakeups),
                }),
            },
        );
    }

    pub(super) fn resume_scope(&self, id: StrandId) {
        let running = self
            .st()
            .strands
            .get_mut(&id)
            .unwrap()
            .running
            .take()
            .unwrap();
        self.poll_scope(id, running);
    }

    fn poll_scope(&self, id: StrandId, mut running: Running) {
        let index = running.index;
        let providers = self.st().strands[&id].bindings[&index].clone();
        running.signal.ready.store(false, Ordering::Release);
        let waker = Waker::from(running.signal.clone());
        let step = self.run_context_in(id, &providers, Some(index), &mut running.temporary, |cx| {
            match (running.body)(cx, &waker) {
                Poll::Ready(result) => result.map(|()| true),
                Poll::Pending => Ok(false),
            }
        });
        match step {
            Err(msg) => self.fail_host(id, msg),
            Ok(true) => {}
            Ok(false) => {
                let mut inner = self.st();
                let f = inner.strands.get_mut(&id).unwrap();
                if f.faulted.is_none() {
                    f.running = Some(running);
                }
            }
        }
    }

    pub(super) fn exit_scope(&self, id: StrandId, index: usize) {
        let (calls, interrupted, busy) = {
            let mut inner = self.st();
            let f = inner.strands.get_mut(&id).unwrap();
            let interrupted = f.running.take_if(|running| running.index == index);
            (
                f.calls.clone(),
                interrupted,
                f.running.as_ref().is_some_and(|r| r._turn.is_some()),
            )
        };
        // 若另一条件块暂时挂起，编排线程已经独占此线，只撤回失效的部分。
        let held = interrupted.and_then(|r| {
            drop(r.body);
            r._turn
        });
        let _turn = if held.is_some() {
            held
        } else if busy {
            None
        } else {
            let Ok(turn) = calls.enter_owned() else {
                self.fail_host(id, "`during` cannot leave the call queue".into());
                return;
            };
            Some(turn)
        };
        let effects = {
            let mut inner = self.st();
            let f = inner.strands.get_mut(&id).unwrap();
            // 每次进入只登记一批，涵盖挂起前后所有成功步骤。
            let i = f
                .acc
                .iter()
                .rposition(|inv| matches!(inv, Inverse::Host { scope: Some(n), .. } if *n == index))
                .expect("a running `during` has no undo point");
            let Inverse::Host { effects, .. } = f.acc.remove(i) else {
                unreachable!()
            };
            effects
        };
        drop(effects);
        self.finish_exit(id, index);
    }

    pub(super) fn finish_exit(&self, id: StrandId, index: usize) {
        let mut inner = self.st();
        let f = inner.strands.get_mut(&id).unwrap();
        f.bindings.remove(&index);
        let path = f.plan.during[index].path.clone();
        inner.events.push(Event::During {
            id,
            path,
            entered: false,
        });
    }

    pub(super) fn fire_next(&self) -> bool {
        let idle = Waker::from(self.wakeups.clone());
        let Some((sequence, id)) = self.st().next_fire(&idle) else {
            return false;
        };
        let calls = self.st().strands[&id].calls.clone();
        let Some(_turn) = calls.enter_if_idle() else {
            // 检查后有新调用进入。若它已经完成，则下一轮立即重试。
            return calls.is_open() && !calls.busy_or_notify(&idle);
        };
        self.fire(id, sequence);
        true
    }

    /// 调用方持有本线的执行权。
    pub(super) fn fire(&self, id: StrandId, sequence: u64) {
        let action = self
            .st()
            .strands
            .get_mut(&id)
            .unwrap()
            .quiet
            .remove(&sequence)
            .unwrap();
        let effects = action.fire();
        let mut inner = self.st();
        inner.strands.get_mut(&id).unwrap().acc.push(Inverse::Host {
            scope: None,
            effects,
        });
        inner.events.push(Event::Fired { id, sequence });
    }
}
