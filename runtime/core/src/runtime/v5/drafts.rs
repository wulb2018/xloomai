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
        let saved = self
            .key
            .take()
            .ok_or("the draft was discarded or replaced")?;
        if self.deadline.is_some_and(|end| self.clock.instant() >= end) {
            return Err("the draft has expired".into());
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
        let draft = output.draft.as_ref().ok_or("this is not a draft")?;
        let st = self.st();
        let f = st.strands.get(&draft.id).ok_or("the tool was removed")?;
        if !Arc::ptr_eq(&draft.generation, &f.calls) || !f.calls.is_open() {
            return Err("the draft is no longer valid".into());
        }
        let store = &f
            .native
            .as_ref()
            .ok_or("the instance is not active")?
            .drafts;
        let key = Arc::new(Key {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            store: Arc::downgrade(store),
        });
        let deadline = timeout
            .map(|d| {
                self.clock
                    .instant()
                    .checked_add(d)
                    .ok_or("the draft lifetime is too long")
            })
            .transpose()?;
        let mut drafts = store.lock().unwrap();
        let timer = deadline.map(|at| self.clock.notify_at(at, Waker::from(key.clone())));
        drafts.insert(
            key.id,
            Saved {
                // 草稿只属于这一代，换线后作废，不必留住旧镜像。
                output: ToolOutput {
                    _lease: None,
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
