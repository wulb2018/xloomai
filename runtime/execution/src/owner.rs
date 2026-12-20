use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

/// 句柄不含地址，来自别的主人或已释放的句柄不会命中新分配的值。
#[derive(Debug, Copy, Clone, Hash, PartialEq, Eq)]
pub struct ValueId(u64);

struct Retired(Box<[u8]>, Arc<AtomicUsize>);
impl Drop for Retired {
    fn drop(&mut self) {
        self.1.fetch_sub(self.0.len(), Ordering::Relaxed);
    }
}
pub struct ReadGuard {
    _reader: crate::Reader<Retired>,
}

/// 按主人逐个释放的值。块、调用、容器及线的存储相互独立，共用字节计数器。
#[derive(Default)]
pub struct Owner {
    values: HashMap<ValueId, Box<[u8]>>,
    live: Arc<AtomicUsize>,
    bytes: usize,
    generations: crate::Generations<Retired>,
}

impl Owner {
    pub fn new(live: Arc<AtomicUsize>) -> Self {
        Self {
            live,
            values: HashMap::new(),
            bytes: 0,
            generations: Default::default(),
        }
    }

    pub fn activation(&self) -> ReadGuard {
        ReadGuard {
            _reader: self.generations.enter(),
        }
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn copy(&mut self, bytes: &[u8]) -> ValueId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = ValueId(NEXT.fetch_add(1, Ordering::Relaxed));
        self.values.insert(id, bytes.into());
        self.live.fetch_add(bytes.len(), Ordering::Relaxed);
        self.bytes += bytes.len();
        id
    }

    pub fn get(&self, id: ValueId) -> Option<&[u8]> {
        self.values.get(&id).map(AsRef::as_ref)
    }

    pub fn replace(&mut self, id: ValueId, bytes: &[u8]) -> bool {
        let Some(value) = self.values.get_mut(&id) else {
            return false;
        };
        let old = std::mem::replace(value, bytes.into());
        self.live.fetch_add(bytes.len(), Ordering::Relaxed);
        self.bytes = self.bytes - old.len() + bytes.len();
        self.generations.retire(Retired(old, self.live.clone()));
        true
    }

    pub fn remove(&mut self, id: ValueId) -> bool {
        let Some(value) = self.values.remove(&id) else {
            return false;
        };
        self.bytes -= value.len();
        self.generations.retire(Retired(value, self.live.clone()));
        true
    }

    /// 临时主人在函数返回时回收，包括提前返回错误的路径。
    pub fn block<T>(&self, body: impl FnOnce(&mut Owner) -> T) -> T {
        body(&mut Self::new(self.live.clone()))
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.live.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}
