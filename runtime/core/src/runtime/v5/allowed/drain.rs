//! 放行、只准撤销效应、彻底封口。信号量只限并发，实际工作由 Turn 登记。
use super::*;
use std::sync::Condvar;
use tokio::sync::OwnedSemaphorePermit;

#[derive(PartialEq)]
enum Phase {
    Open,
    Undo,
    Closed,
}

struct State {
    phase: Phase,
    workers: Vec<Worker>,
}

struct Worker {
    stop: Arc<Stop>,
    undo: bool,
}

impl State {
    fn drained(&self) -> bool {
        self.phase == Phase::Closed && self.workers.is_empty()
    }

    fn accepts(&self, undo: bool) -> bool {
        self.phase == Phase::Open || (undo && self.phase == Phase::Undo)
    }
}

pub(super) struct Gate {
    pub(super) readers: resources::Parent<readers::FileSlot>,
    place: String,
    state: Mutex<State>,
    done: Condvar,
}

impl Gate {
    fn count(&self, counts: &mut GrantCounts) {
        let state = self.state.lock().unwrap();
        match state.phase {
            Phase::Open => counts.open += 1,
            Phase::Undo => counts.undo_only += 1,
            Phase::Closed if !state.workers.is_empty() => counts.draining += 1,
            Phase::Closed => return,
        }
        counts.work += state.workers.len();
    }

    pub(super) fn new(place: String) -> Self {
        Self {
            readers: resources::Parent::new(&readers::TABLE),
            place,
            state: Mutex::new(State {
                phase: Phase::Open,
                workers: vec![],
            }),
            done: Condvar::new(),
        }
    }

    pub(super) fn open(&self) -> bool {
        self.state.lock().unwrap().phase == Phase::Open
    }

    pub(super) fn closed(&self) -> bool {
        self.state.lock().unwrap().phase == Phase::Closed
    }

    pub(super) fn accepts(&self, undo: bool) -> bool {
        self.state.lock().unwrap().accepts(undo)
    }

    pub(super) fn drained(&self) -> bool {
        self.state.lock().unwrap().drained()
    }

    // 在运行时锁里选定这一代，只有第一个收回者推进生命周期。
    pub(super) fn leave(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.phase != Phase::Open {
            return false;
        }
        state.phase = Phase::Undo;
        true
    }

    // 没有对应依赖，但可能被用作工作目录。拆线负责取消，已有登记仍要排空。
    pub(super) fn forget_early(&self) {
        let mut state = self.state.lock().unwrap();
        if state.phase == Phase::Open {
            state.phase = Phase::Closed;
            self.done.notify_all();
            drop(state);
            self.readers.revoke();
        }
    }

    fn cancel(&self, close: bool) {
        let workers = {
            let mut state = self.state.lock().unwrap();
            if close {
                state.phase = Phase::Closed;
                self.done.notify_all();
            }
            state
                .workers
                .iter()
                .filter(|w| close || !w.undo)
                .map(|w| w.stop.clone())
                .collect::<Vec<_>>()
        };
        for stop in workers {
            stop.cancel();
        }
    }

    fn wait_for(&self, start: Instant, wait: Duration, done: impl Fn(&State) -> bool) -> bool {
        let mut state = self.state.lock().unwrap();
        while !done(&state) {
            let left = wait.saturating_sub(start.elapsed());
            if left.is_zero() {
                return false;
            }
            state = self.done.wait_timeout(state, left).unwrap().0;
        }
        true
    }

    // 等到了信号量也要重新检查，防止之前拿走的 Site 在收回后开始工作。
    pub(super) fn enter(
        self: &Arc<Self>,
        undo: bool,
        stop: Arc<Stop>,
        permit: Option<OwnedSemaphorePermit>,
    ) -> Option<Turn> {
        let mut state = self.state.lock().unwrap();
        if !state.accepts(undo) || stop.stopped() {
            return None;
        }
        state.workers.push(Worker {
            stop: stop.clone(),
            undo,
        });
        Some(Turn {
            gate: self.clone(),
            stop,
            _permit: permit,
            output_valid: None,
        })
    }
}

/// 只带出登记状态，不带出 Site、文件夹或程序。在运行时锁外逐个读。
pub(in crate::runtime) struct Observation(Vec<(Kind, Arc<Gate>)>);

impl Allowed {
    pub(in crate::runtime) fn observation(&self) -> Observation {
        Observation(
            self.sites
                .iter()
                .map(|g| (g.site.what.kind(), g.site.gate.clone()))
                .collect(),
        )
    }
}

impl Observation {
    pub(in crate::runtime) fn counts(
        self,
    ) -> (
        GrantCounts,
        GrantCounts,
        GrantCounts,
        GrantCounts,
        GrantCounts,
        GrantCounts,
        GrantCounts,
    ) {
        let mut consoles = GrantCounts::default();
        let mut clocks = GrantCounts::default();
        let mut environments = GrantCounts::default();
        let mut events = GrantCounts::default();
        let mut native = GrantCounts::default();
        let mut folders = GrantCounts::default();
        let mut programs = GrantCounts::default();
        for (kind, gate) in self.0 {
            gate.count(match kind {
                Kind::Folder | Kind::Files | Kind::Directory | Kind::Changes => &mut folders,
                Kind::Program | Kind::Sessions | Kind::Supervisor => &mut programs,
                Kind::Environment => &mut environments,
                Kind::Console | Kind::Terminal => &mut consoles,
                Kind::Clock => &mut clocks,
                Kind::Events => &mut events,
                Kind::Gui
                | Kind::Browser
                | Kind::Diagnostics
                | Kind::Maintenance
                | Kind::Camera
                | Kind::Ports
                | Kind::Printer
                | Kind::Compute
                | Kind::Graphics
                | Kind::Discovery
                | Kind::Inspector
                | Kind::Launcher
                | Kind::MediaOutput
                | Kind::Media
                | Kind::VoiceInput
                | Kind::Speech
                | Kind::Audio
                | Kind::Administration
                | Kind::Credentials
                | Kind::Identity
                | Kind::Links
                | Kind::Views
                | Kind::Server
                | Kind::Tcp
                | Kind::Udp
                | Kind::Listener
                | Kind::Resolver
                | Kind::Native => &mut native,
            });
        }
        (
            folders,
            programs,
            native,
            events,
            environments,
            consoles,
            clocks,
        )
    }
}

/// 交给真正做事的线程。取消等待、丢弃 JoinHandle 都不能提前交还。
pub(in crate::runtime::v5) struct Turn {
    gate: Arc<Gate>,
    pub(super) stop: Arc<Stop>,
    _permit: Option<OwnedSemaphorePermit>,
    pub(super) output_valid: Option<Arc<std::sync::atomic::AtomicBool>>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut state = self.gate.state.lock().unwrap();
        state.workers.retain(|w| !Arc::ptr_eq(&w.stop, &self.stop));
        if state.workers.is_empty() {
            self.gate.done.notify_all();
        }
    }
}

impl Turn {
    pub(in crate::runtime::v5) fn accepts(&self, undo: bool) -> bool {
        self.gate.accepts(undo)
            && self
                .output_valid
                .as_ref()
                .is_none_or(|v| v.load(std::sync::atomic::Ordering::Acquire))
    }

    pub(super) fn idle(mut self) -> Self {
        self._permit.take();
        self
    }
}

/// 一次收回选中的授权。没有当前放行时，覆盖该键仍在排空的旧代。
/// 不持有运行时，也不查找以后同名的放行。
#[derive(Clone)]
pub struct LocalDrain(Vec<Arc<Gate>>);

impl LocalDrain {
    /// 已不再接受任何操作，包括撤销效应。已登记的操作可能还在执行。
    pub fn is_closed(&self) -> bool {
        self.0.iter().all(|g| g.closed())
    }

    /// 在宿主管理线程等待封口和后台工作退出。零时限只查询，可反复调用。
    pub fn wait(&self, wait: Duration) -> bool {
        let start = Instant::now();
        self.0
            .iter()
            .all(|g| g.wait_for(start, wait, State::drained))
    }

    pub(super) fn confirm(
        &self,
        strand: &str,
        key: &str,
        wait: Duration,
        start: Instant,
    ) -> Result<(), String> {
        if self.wait(wait.saturating_sub(start.elapsed())) {
            return Ok(());
        }
        let Some(place) = self.0.iter().find(|g| !g.drained()) else {
            return Ok(());
        };
        Err(format!(
            "{strand}.{key} was revoked, but {wait:?} later {} is still in use",
            place.place
        ))
    }
}

impl Runtime {
    /// 收回当前放行并取得复核凭据。先拒绝普通操作，给生命周期撤销效应留出 grace。
    /// 零时限跳过编排。并发收回同一代时沿用先到者的宽限期。
    pub fn revoke_local(&self, strand: &str, key: &str, grace: Duration) -> LocalDrain {
        let site = {
            let mut st = self.st();
            st.allowed.prune();
            let Some(g) = st.allowed.find(strand, key) else {
                return LocalDrain(
                    st.allowed
                        .sites
                        .iter()
                        .filter(|g| g.strand == strand && g.key == key)
                        .map(|g| g.site.gate.clone())
                        .collect(),
                );
            };
            if !g.site.gate.leave() {
                return LocalDrain(vec![g.site.gate.clone()]);
            }
            g.site.clone()
        };
        self.finish_local(&site, grace)
    }

    pub(super) fn finish_local(&self, site: &Site, grace: Duration) -> LocalDrain {
        let start = Instant::now();
        site.gate.readers.revoke();
        self.wakeups.notify();
        if !grace.is_zero() {
            // 编排的卸载步骤会同步等在途调用。先通知读和程序取消，
            // 在编排锁外限时等工作线程，尤其是必须写完的操作。
            site.gate.cancel(false);
            site.gate.wait_for(start, grace, |s| s.workers.is_empty());
            while self.st().relied(site.id) {
                let left = grace.saturating_sub(start.elapsed());
                if left.is_zero() {
                    break;
                }
                // 大时限分段，避免 run_until 的绝对时间溢出。
                self.run_until(left.min(Duration::from_secs(86400)), |rt| {
                    !rt.st().relied(site.id)
                });
            }
        }
        site.gate.cancel(true);
        site.turns.close();
        self.wakeups.notify();
        LocalDrain(vec![site.gate.clone()])
    }

    /// 收回并确认排空。超时不恢复授权。要跨同名再次放行复核，使用 revoke_local。
    pub fn disallow(&self, strand: &str, key: &str, wait: Duration) -> Result<(), String> {
        let start = Instant::now();
        self.revoke_local(strand, key, wait)
            .confirm(strand, key, wait, start)
    }
}
