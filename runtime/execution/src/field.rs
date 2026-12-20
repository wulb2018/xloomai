use crate::Effects;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Exclusive,
    Layered,
}

/// 外部字段的原始存储。replace 在一次操作内比较并写入，返回写入前的字节。
pub trait FieldStorage: Send + Sync {
    fn read(&self, dst: &mut [u8]) -> Result<(), String>;
    fn replace(&self, src: &[u8], expected: Option<&[u8]>) -> Result<Vec<u8>, String>;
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
    Local(Vec<u8>),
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
        Self::with_storage(name.into(), access, value.len(), Storage::Local(value))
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
        self.try_read().expect("字段读取失败")
    }

    pub fn try_read(&self) -> Result<Vec<u8>, String> {
        let s = self.state.lock().unwrap();
        match &s.storage {
            Storage::Local(value) => Ok(value.clone()),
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
            Storage::Local(value) => value.copy_from_slice(bytes),
        }
        Ok(())
    }

    fn check_size(&self, bytes: &[u8]) -> Result<(), String> {
        if self.width != bytes.len() || bytes.is_empty() {
            return Err(format!("字段 {} 的写入宽度无效", self.name));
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
        s.next = id.checked_add(1).ok_or("字段写入序号耗尽")?;
        let before = match &mut s.storage {
            Storage::External(storage) => storage.replace(bytes, None)?,
            Storage::Local(value) => std::mem::replace(value, bytes.to_vec()),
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
            Storage::Local(value) if *value == layer.written => {
                *value = layer.before;
                true
            }
            Storage::Local(_) => false,
        };
        if !restored {
            // 外部已接管。旧层此后即使恰好与当前值相等，也不能再覆盖。
            s.layers.clear();
            return true;
        }
        false
    }
}
