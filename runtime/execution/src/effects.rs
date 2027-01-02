use crate::CallQueue;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread;
use std::time::Duration;

type Undo = Box<dyn FnOnce() + Send>;
enum Action {
    Sync(Undo),
    Async(
        Box<dyn FnOnce() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send>,
    ),
}
type Fire = Box<dyn FnOnce() -> Undo + Send>;
type Commit = Box<dyn FnOnce() + Send>;

/// 已转交宿主、尚未触发的动作。直接丢弃时不执行动作或补偿。
pub struct Deferred(Fire);

impl Deferred {
    pub fn fire(self) -> Effects {
        let mut effects = Effects::default();
        effects.undo.push(Action::Sync((self.0)()));
        effects
    }
}

/// 宿主负责的逆操作或补偿。成功的子块移交给父块，未移交的部分离开作用域时撤回。
#[derive(Default)]
pub struct Effects {
    undo: Vec<Action>,
    quiet: VecDeque<(u64, Fire)>,
    commit: Vec<Commit>,
}

impl Effects {
    pub fn record(&mut self, undo: impl FnOnce() + Send + 'static) {
        self.undo.push(Action::Sync(Box::new(undo)));
    }
    pub fn record_async<F>(&mut self, undo: impl FnOnce() -> F + Send + 'static)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.undo
            .push(Action::Async(Box::new(move || Box::pin(undo()))));
    }
    pub async fn unwind(mut self) {
        while let Some(action) = self.undo.pop() {
            match action {
                Action::Sync(f) => f(),
                Action::Async(f) => f().await,
            }
        }
    }

    pub fn len(&self) -> usize {
        self.undo.len() + self.quiet.len() + self.commit.len()
    }

    /// 已生效的逆操作数量。不包括仍可直接丢弃的延迟动作。
    pub fn undo_count(&self) -> usize {
        self.undo.len()
    }

    pub fn is_empty(&self) -> bool {
        self.undo.is_empty() && self.quiet.is_empty() && self.commit.is_empty()
    }

    /// 登记最外层调用成功后才执行的动作。先被撤销时直接丢弃，由动作捕获的值自行清理。
    pub fn on_commit(&mut self, action: impl FnOnce() + Send + 'static) {
        self.commit.push(Box::new(action));
    }

    /// 取出成功后要执行的动作，由宿主按登记顺序执行。
    pub fn take_commits(&mut self) -> Vec<impl FnOnce() + Send + 'static> {
        std::mem::take(&mut self.commit)
    }

    /// 有只能在调用成功以后执行的动作。织入期间和延迟动作里不允许登记它们。
    pub fn has_deferred(&self) -> bool {
        !self.quiet.is_empty() || !self.commit.is_empty()
    }

    /// 延迟到静止点。动作返回补偿，未运行就被撤销时直接丢弃。
    pub fn after_quiet<U: FnOnce() + Send + 'static>(
        &mut self,
        fire: impl FnOnce() -> U + Send + 'static,
    ) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        self.quiet
            .push_back((seq, Box::new(move || Box::new(fire()))));
    }

    pub fn next_quiet(&self) -> Option<u64> {
        self.quiet.front().map(|(seq, _)| *seq)
    }

    /// 取出一项，在宿主状态锁外执行。返回的账本应按实际执行顺序登记。
    pub fn take_quiet(&mut self) -> Option<impl FnOnce() -> Effects + Send + 'static> {
        self.pop_quiet().map(|(_, action)| move || action.fire())
    }

    /// 分离未触发的动作，供宿主按跨线登记顺序调度。
    pub fn pop_quiet(&mut self) -> Option<(u64, Deferred)> {
        self.quiet
            .pop_front()
            .map(|(seq, fire)| (seq, Deferred(fire)))
    }

    /// 将已经成功的步骤移入同一撤销点。
    pub fn append(&mut self, mut child: Self) {
        self.undo.append(&mut child.undo);
        self.quiet.append(&mut child.quiet);
        self.commit.append(&mut child.commit);
    }

    /// 嵌套撤销点。失败时在交还错误前执行子块的全部逆操作。
    pub fn trial<T, E>(&mut self, body: impl FnOnce(&mut Effects) -> Result<T, E>) -> Result<T, E> {
        let mut child = Self::default();
        let value = body(&mut child)?;
        self.append(child);
        Ok(value)
    }

    /// 固定字段和列表统一按源索引调度。外层 Err 表示 ? 传播，普通 Result 可以作为 T 返回。
    /// 先等所有已启动分支退出，随后才回滚或移交整个块的效应。
    pub fn together<T: Send, E: Send>(
        &mut self,
        count: usize,
        limit: Option<usize>,
        run: impl Fn(usize, &Branch) -> Result<T, E> + Sync,
    ) -> Result<Vec<T>, GroupError<E>> {
        if limit == Some(0) {
            return Err(GroupError::ZeroLimit);
        }
        let workers = limit.unwrap_or(count).min(count);
        let branch = Branch::default();
        let error = Mutex::new(None);
        let mut values: Vec<Option<T>> = (0..count).map(|_| None).collect();
        let fail = |reason| {
            let mut first = error.lock().unwrap();
            if first.is_none() {
                *first = Some(reason);
                branch.cancel();
            }
        };
        // 最多创建 limit 个工作线程。处理完一个下标再领取下一个。
        thread::scope(|scope| {
            let mut handles = Vec::new();
            for _ in 0..workers {
                let Some(first) = branch.next(count) else {
                    break;
                };
                let (branch, run, fail) = (&branch, &run, &fail);
                let worker = crate::thread("x-branch").spawn_scoped(scope, move || {
                    let mut done = Vec::new();
                    let mut next = Some(first);
                    while let Some(index) = next {
                        if branch.cancelled() {
                            break;
                        }
                        match run(index, branch) {
                            Ok(value) => done.push((index, value)),
                            Err(e) => {
                                fail(GroupError::Propagated { index, error: e });
                                break;
                            }
                        }
                        next = branch.next(count);
                    }
                    done
                });
                match worker {
                    Ok(handle) => handles.push(handle),
                    Err(e) => {
                        fail(GroupError::Spawn(e));
                        break;
                    }
                }
            }
            for handle in handles {
                for (index, value) in handle.join().expect("a host branch stopped unexpectedly") {
                    values[index] = Some(value);
                }
            }
        });
        if let Some(reason) = branch.progress.into_inner().unwrap().failure {
            return Err(GroupError::Failed(reason));
        }
        if let Some(e) = error.into_inner().unwrap() {
            return Err(e);
        }
        let effects = branch.effects.into_inner().unwrap();
        self.append(effects);
        Ok(values
            .into_iter()
            .map(|v| v.expect("a branch returned no result"))
            .collect())
    }
}

impl Drop for Effects {
    fn drop(&mut self) {
        while let Some(undo) = self.undo.pop() {
            match undo {
                Action::Sync(f) => f(),
                Action::Async(f) => crate::scheduler::block_on(f()),
            }
        }
    }
}

#[derive(Debug)]
pub enum GroupError<E> {
    ZeroLimit,
    NegativeLimit(i64),
    Failed(String),
    Spawn(std::io::Error),
    Propagated { index: usize, error: E },
}

#[derive(Default)]
struct Progress {
    next: usize,
    cancelled: bool,
    failure: Option<String>,
    queues: Vec<Weak<CallQueue>>,
}

/// 并行块共享的取消信号和撤销顺序。每个可能挂起的调用都要检查取消信号。
#[derive(Default)]
pub struct Branch {
    progress: Mutex<Progress>,
    wake: Condvar,
    effects: Mutex<Effects>,
}

impl Branch {
    /// 接收已经由分支执行的调用账本，所有分支退出后统一提交或撤销。
    pub fn append(&self, effects: Effects) {
        self.effects.lock().unwrap().append(effects);
    }

    /// 分支成功后才有机会触发，整个并行块失败时随账本丢弃。
    pub fn after_quiet<U: FnOnce() + Send + 'static>(
        &self,
        fire: impl FnOnce() -> U + Send + 'static,
    ) {
        self.effects.lock().unwrap().after_quiet(fire);
    }
    fn next(&self, count: usize) -> Option<usize> {
        let mut state = self.progress.lock().unwrap();
        if state.cancelled || state.next == count {
            return None;
        }
        let index = state.next;
        state.next += 1;
        Some(index)
    }

    pub(crate) fn watch(&self, queue: &Arc<CallQueue>) {
        let mut state = self.progress.lock().unwrap();
        let q = Arc::downgrade(queue);
        if !state.cancelled && !state.queues.iter().any(|other| other.ptr_eq(&q)) {
            state.queues.push(q);
        }
    }

    /// fail 使整根线失败，优先于普通的错误传播。调用者随后应退出分支。
    pub fn fail(&self, reason: impl Into<String>) {
        self.progress
            .lock()
            .unwrap()
            .failure
            .get_or_insert(reason.into());
        self.cancel();
    }

    fn cancel(&self) {
        let queues = {
            let mut state = self.progress.lock().unwrap();
            state.cancelled = true;
            std::mem::take(&mut state.queues)
        };
        self.wake.notify_all();
        // 不持有 progress 锁，取号线程会在队列锁内检查取消。
        for queue in queues.into_iter().filter_map(|q| q.upgrade()) {
            queue.wake_cancelled();
        }
    }

    pub fn cancelled(&self) -> bool {
        self.progress.lock().unwrap().cancelled
    }

    /// 返回 true 表示完成了等待，false 表示被其他分支取消。
    pub fn wait(&self, duration: Duration) -> bool {
        let state = self.progress.lock().unwrap();
        let (state, _) = self
            .wake
            .wait_timeout_while(state, duration, |s| !s.cancelled)
            .unwrap();
        !state.cancelled
    }

    /// 短操作的生效与登记共用同一顺序。等待和耗时计算应在此方法外进行。
    pub fn effect<T, U: FnOnce() + Send + 'static>(
        &self,
        apply: impl FnOnce() -> (T, U),
    ) -> Option<T> {
        let mut log = self.effects.lock().unwrap();
        if self.cancelled() {
            return None;
        }
        let (value, undo) = apply();
        log.record(undo);
        Some(value)
    }
}
