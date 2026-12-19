use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

/// 句柄不含地址，来自别的主人或已释放的句柄不会命中新分配的值。
#[derive(Debug, Copy, Clone, Hash, PartialEq, Eq)]
pub struct ValueId(u64);

/// 按主人逐个释放的值。块、调用、容器及线的存储相互独立，共用字节计数器。
#[derive(Default)]
pub struct Owner {
    values: HashMap<ValueId, Box<[u8]>>,
    live: Arc<AtomicUsize>,
    bytes: usize,
}

impl Owner {
    pub fn new(live: Arc<AtomicUsize>) -> Self {
        Self {
            live,
            values: HashMap::new(),
            bytes: 0,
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
        let old = value.len();
        *value = bytes.into();
        if bytes.len() >= old {
            self.live.fetch_add(bytes.len() - old, Ordering::Relaxed);
        } else {
            self.live.fetch_sub(old - bytes.len(), Ordering::Relaxed);
        }
        self.bytes = self.bytes - old + bytes.len();
        true
    }

    pub fn remove(&mut self, id: ValueId) -> bool {
        let Some(value) = self.values.remove(&id) else {
            return false;
        };
        self.live.fetch_sub(value.len(), Ordering::Relaxed);
        self.bytes -= value.len();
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
