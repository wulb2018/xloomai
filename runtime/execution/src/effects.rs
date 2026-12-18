use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::Duration;

/// 宿主负责的逆操作或补偿。成功的子块移交给父块，未移交的部分离开作用域时撤回。
#[derive(Default)]
pub struct Effects {
    undo: Vec<Box<dyn FnOnce() + Send>>,
}

impl Effects {
    pub fn record(&mut self, undo: impl FnOnce() + Send + 'static) {
        self.undo.push(Box::new(undo));
    }

    pub fn len(&self) -> usize {
        self.undo.len()
    }

    pub fn is_empty(&self) -> bool {
        self.undo.is_empty()
    }

    /// 嵌套撤销点。失败时在交还错误前执行子块的全部逆操作。
    pub fn trial<T, E>(&mut self, body: impl FnOnce(&mut Effects) -> Result<T, E>) -> Result<T, E> {
        let mut child = Self::default();
        let value = body(&mut child)?;
        self.undo.append(&mut child.undo);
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
                let worker = thread::Builder::new().spawn_scoped(scope, move || {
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
                for (index, value) in handle.join().expect("宿主分支异常退出") {
                    values[index] = Some(value);
                }
            }
        });
        if let Some(e) = error.into_inner().unwrap() {
            return Err(e);
        }
        let mut effects = branch.effects.into_inner().unwrap();
        self.undo.append(&mut effects.undo);
        Ok(values
            .into_iter()
            .map(|v| v.expect("分支未返回结果"))
            .collect())
    }
}

impl Drop for Effects {
    fn drop(&mut self) {
        while let Some(undo) = self.undo.pop() {
            undo();
        }
    }
}

#[derive(Debug)]
pub enum GroupError<E> {
    ZeroLimit,
    Spawn(std::io::Error),
    Propagated { index: usize, error: E },
}

#[derive(Default)]
struct Progress {
    next: usize,
    cancelled: bool,
}

/// 并行块共享的取消信号和撤销顺序。每个可能挂起的调用都要检查取消信号。
#[derive(Default)]
pub struct Branch {
    progress: Mutex<Progress>,
    wake: Condvar,
    effects: Mutex<Effects>,
}

impl Branch {
    fn next(&self, count: usize) -> Option<usize> {
        let mut state = self.progress.lock().unwrap();
        if state.cancelled || state.next == count {
            return None;
        }
        let index = state.next;
        state.next += 1;
        Some(index)
    }

    fn cancel(&self) {
        self.progress.lock().unwrap().cancelled = true;
        self.wake.notify_all();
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
