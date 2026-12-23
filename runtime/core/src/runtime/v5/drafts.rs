//! 草稿归本代实例所有。许可只持弱引用，不能阻止拆出或把内存带到下一代。
use super::*;
use std::{sync::Weak, task::Wake, time::Instant};

pub(super) type Store = Arc<Mutex<HashMap<u64, Saved>>>;
pub(super) struct Saved {
    output: ToolOutput,
    inputs: Vec<Box<[u8]>>,
    _timer: Option<scheduler::Alarm>,
}
struct Key {
    id: u64,
    store: Weak<Mutex<HashMap<u64, Saved>>>,
}
impl Key {
    fn take(&self) -> Option<Saved> {
        self.store.upgrade()?.lock().unwrap().remove(&self.id)
    }
}
impl Wake for Key {
    fn wake(self: Arc<Self>) {
        self.take();
    }
}
pub struct StoredDraft {
    clock: scheduler::Clock,
    key: Arc<Key>,
    deadline: Option<Instant>,
}
impl Drop for StoredDraft {
    fn drop(&mut self) {
        self.key.take();
    }
}
impl StoredDraft {
    pub fn id(&self) -> u64 {
        self.key.id
    }
    pub fn valid(&self) -> bool {
        self.deadline.is_none_or(|end| self.clock.instant() < end)
            && self.key.store.upgrade().is_some_and(|s| {
                s.lock()
                    .unwrap()
                    .get(&self.key.id)
                    .and_then(|d| d.output.draft.as_ref())
                    .is_some_and(|d| d.generation.is_open())
            })
    }
    fn open(&self) -> Result<Saved, String> {
        let saved = self.key.take().ok_or("草稿已释放或已换代")?;
        if self.deadline.is_some_and(|end| self.clock.instant() >= end) {
            return Err("草稿已过期".into());
        }
        Ok(saved)
    }
    /// 同 [`StoredDraft::apply`]，在异步代码里等它做完。
    pub(super) async fn commit(self, rt: &Runtime) -> Result<(), String> {
        let saved = self.open()?;
        let result = rt.apply_v6(saved.output).await;
        drop(saved.inputs);
        result
    }
    /// 原生层提交入口，模型层另以不可复制的许可封装。
    pub fn apply(self, rt: &Runtime) -> Result<(), String> {
        let saved = self.open()?;
        let result = rt.apply_v5(saved.output);
        drop(saved.inputs);
        result
    }
}

impl Runtime {
    /// 封存草稿及其参数引用的宿主缓冲区。超时、句柄丢弃或本代实例退出时释放。
    pub fn store_draft(
        &self,
        output: ToolOutput,
        inputs: Vec<Box<[u8]>>,
        timeout: Option<Duration>,
    ) -> Result<StoredDraft, String> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let draft = output.draft.as_ref().ok_or("不是草稿")?;
        let st = self.st();
        let f = st.strands.get(&draft.id).ok_or("工具已拆出")?;
        if !Arc::ptr_eq(&draft.generation, &f.calls) || !f.calls.is_open() {
            return Err("草稿已失效".into());
        }
        let store = &f.native.as_ref().ok_or("实例未激活")?.drafts;
        let key = Arc::new(Key {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            store: Arc::downgrade(store),
        });
        let deadline = timeout
            .map(|d| self.clock.instant().checked_add(d).ok_or("草稿有效期过长"))
            .transpose()?;
        let mut drafts = store.lock().unwrap();
        let timer = deadline.map(|at| self.clock.notify_at(at, Waker::from(key.clone())));
        drafts.insert(
            key.id,
            Saved {
                // 草稿只属于这一代，换线后作废，不必留住旧镜像。
                // 草稿的内容是自己的一份，不用拦着线回收内存。
                output: ToolOutput {
                    _lease: None,
                    _reader: None,
                    ..output
                },
                inputs,
                _timer: timer,
            },
        );
        Ok(StoredDraft {
            clock: self.clock.clone(),
            key,
            deadline,
        })
    }
}
