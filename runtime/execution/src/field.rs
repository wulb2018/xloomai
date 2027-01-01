use crate::Effects;
use std::{
    collections::BTreeMap,
    future::poll_fn,
    sync::{Arc, Mutex},
    task::{Poll, Waker},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Exclusive,
    Layered,
}

/// 外部字段的原始存储。replace 在一次操作内比较并写入，返回写入前的字节。
pub trait FieldStorage: Send + Sync {
    fn read(&self, dst: &mut [u8]) -> Result<(), String>;
    fn replace(&self, src: &[u8], expected: Option<&[u8]>) -> Result<Vec<u8>, String>;
    /// 值可能变了的时候叫醒它们。不提供就不能等这个字段变化。
    fn watchers(&self) -> Option<&Watchers> {
        None
    }
}

/// 正在等值变化的一方。先登记再读值：登记之前的写入由这次读看到，之后的会叫醒。
#[derive(Clone, Default)]
pub struct Watchers(Arc<Mutex<(u64, BTreeMap<u64, Waker>)>>);
impl Watchers {
    /// 叫醒所有人，由它们自己重新比较。
    pub fn wake(&self) {
        let all = std::mem::take(&mut self.0.lock().unwrap().1);
        for w in all.into_values() {
            w.wake()
        }
    }
    fn enter(&self) -> Watching {
        let mut s = self.0.lock().unwrap();
        s.0 += 1;
        Watching(self.clone(), s.0)
    }
}
struct Watching(Watchers, u64);
impl Watching {
    fn arm(&self, w: &Waker) {
        self.0 .0.lock().unwrap().1.insert(self.1, w.clone());
    }
}
impl Drop for Watching {
    fn drop(&mut self) {
        let waker = self.0 .0.lock().unwrap().1.remove(&self.1);
        drop(waker)
    }
}

/// 一个固定宽度的宿主字段。所有使用方应共享同一个句柄，外部写入也在同一把锁下完成。
#[derive(Clone)]
pub struct Field {
    name: Arc<str>,
    access: Access,
    width: usize,
    state: Arc<Mutex<State>>,
}

enum Storage {
    Local(Vec<u8>, Watchers),
    External(Arc<dyn FieldStorage>),
}

struct State {
    storage: Storage,
    layers: Vec<Layer>,
    next: u64,
}

struct Layer {
    id: u64,
    before: Vec<u8>,
    written: Vec<u8>,
}

impl Field {
    pub fn new(name: impl Into<Arc<str>>, access: Access, value: impl Into<Vec<u8>>) -> Self {
        let value = value.into();
        Self::with_storage(
            name.into(),
            access,
            value.len(),
            Storage::Local(value, Default::default()),
        )
    }

    fn with_storage(name: Arc<str>, access: Access, width: usize, storage: Storage) -> Self {
        Self {
            width,
            name,
            access,
            state: Arc::new(Mutex::new(State {
                storage,
                layers: vec![],
                next: 0,
            })),
        }
    }

    pub fn backed(
        name: impl Into<Arc<str>>,
        access: Access,
        width: usize,
        storage: Arc<dyn FieldStorage>,
    ) -> Self {
        Self::with_storage(name.into(), access, width, Storage::External(storage))
    }
    pub fn alias(&self, name: impl Into<Arc<str>>) -> Self {
        Self {
            name: name.into(),
            ..self.clone()
        }
    }
    pub fn width(&self) -> usize {
        self.width
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn access(&self) -> Access {
        self.access
    }
    pub fn same_location(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.state, &other.state)
    }
    pub fn read(&self) -> Vec<u8> {
        self.try_read().expect("cannot read the field")
    }

    pub fn try_read(&self) -> Result<Vec<u8>, String> {
        let s = self.state.lock().unwrap();
        match &s.storage {
            Storage::Local(value, _) => Ok(value.clone()),
            Storage::External(storage) => {
                let mut dst = vec![0; self.width];
                storage.read(&mut dst)?;
                Ok(dst)
            }
        }
    }

    pub fn external_write(&self, bytes: &[u8]) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        self.check_size(bytes)?;
        match &mut s.storage {
            Storage::External(storage) => {
                storage.replace(bytes, None)?;
            }
            Storage::Local(value, watchers) => {
                value.copy_from_slice(bytes);
                watchers.wake()
            }
        }
        Ok(())
    }

    /// 等到值和 `old` 不同，返回新值。`normal` 在比较之前整理读到的字节。
    /// 返回的就是用来比较的那一次读。
    pub async fn changed(&self, old: &[u8], normal: impl Fn(&mut [u8])) -> Result<Vec<u8>, String> {
        let watchers = match &self.state.lock().unwrap().storage {
            Storage::Local(_, w) => Some(w.clone()),
            Storage::External(storage) => storage.watchers().cloned(),
        };
        let watching = watchers
            .ok_or_else(|| format!("cannot wait for changes of field {}", self.name))?
            .enter();
        poll_fn(|cx| {
            watching.arm(cx.waker());
            let mut now = self.try_read()?;
            normal(&mut now);
            if now == old {
                Poll::Pending
            } else {
                Poll::Ready(Ok(now))
            }
        })
        .await
    }

    fn check_size(&self, bytes: &[u8]) -> Result<(), String> {
        if self.width != bytes.len() || bytes.is_empty() {
            return Err(format!("invalid write width of field {}", self.name));
        }
        Ok(())
    }

    /// 占用在装配时检查。每次写入登记独立撤销项，同一根线可以重复写。
    pub fn assign(
        &self,
        log: &mut Effects,
        bytes: &[u8],
        drift: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        self.check_size(bytes)?;
        let id = s.next;
        s.next = id
            .checked_add(1)
            .ok_or("no more write numbers for the field")?;
        let before = match &mut s.storage {
            Storage::External(storage) => storage.replace(bytes, None)?,
            Storage::Local(value, watchers) => {
                let before = std::mem::replace(value, bytes.to_vec());
                watchers.wake();
                before
            }
        };
        s.layers.push(Layer {
            id,
            before,
            written: bytes.to_vec(),
        });
        let field = self.clone();
        log.record(move || {
            if field.remove(id) {
                drift();
            }
        });
        Ok(())
    }

    fn remove(&self, id: u64) -> bool {
        let mut s = self.state.lock().unwrap();
        let Ok(i) = s.layers.binary_search_by_key(&id, |layer| layer.id) else {
            return false;
        };
        let layer = s.layers.remove(i);
        if let Some(above) = s.layers.get_mut(i) {
            // 中间层被抽走时只修正上一层的恢复值。若两次写之间已经漂移，保留外部值。
            if above.before == layer.written {
                above.before = layer.before;
                return false;
            }
            // 外部值隔开了上下两段。即使它和更早某一层写入的值相同，
            // 下面这些层也不再拥有恢复权。
            s.layers.drain(..i);
            return true;
        }
        let restored = match &mut s.storage {
            Storage::External(storage) => storage
                .replace(&layer.before, Some(&layer.written))
                .is_ok_and(|prev| prev == layer.written),
            Storage::Local(value, watchers) if *value == layer.written => {
                *value = layer.before;
                watchers.wake();
                true
            }
            Storage::Local(..) => false,
        };
        if !restored {
            // 外部已接管。旧层此后即使恰好与当前值相等，也不能再覆盖。
            s.layers.clear();
            return true;
        }
        false
    }
}
