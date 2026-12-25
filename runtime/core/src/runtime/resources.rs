//! 宿主内部的分代资源表。提供方负责授权、停止协议和实际排空。
use super::{ConnectionCounts, Inner, StrandId};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// 一个共享配额的资源族。类型在对象的整个生命期保持不变。
pub(super) trait Managed: Send + Sync + 'static {
    type Kind: Eq;
    fn kind(&self) -> Self::Kind;
    fn stop(&self);
}

/// 低 32 位是槽，高 31 位是代。不同表的新槽也不重号，复用只在原表内进行。
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct Key(i64);

// 仅在某张表没有空闲槽时取一次，常规复用不碰全局计数器。
static LAST_SLOT: Mutex<u32> = Mutex::new(0);

/// 当前执行的镜像实例。相同名称或声明版本不代表同一次织入。
pub(super) struct Owner<'a> {
    pub instance: &'a Arc<Mutex<Inner>>,
    pub strand: StrandId,
    pub version: &'a Arc<super::v5::Metadata>,
}

/// 一个父授权关联一张表。封口只影响该代子项，旧票据不能向下一代发布。
pub(super) struct Parent<T: Managed> {
    table: &'static Table<T>,
    closed: Arc<AtomicBool>,
}

struct Entry<T: Managed> {
    version: Weak<super::v5::Metadata>,
    parent: Arc<AtomicBool>,
    // 弱引用保留分配身份，不延长运行时的生命期。换线后不能沿用旧 StrandId。
    instance: Weak<Mutex<Inner>>,
    strand: StrandId,
    charged: bool,
    closing: bool,
    object: Option<Weak<Handle<T>>>,
}

struct State<T: Managed> {
    entries: BTreeMap<Key, Entry<T>>,
    free: Vec<Key>,
}

pub(super) struct Table<T: Managed> {
    limit: usize,
    state: Mutex<State<T>>,
}

impl<T: Managed> Table<T> {
    pub(super) const fn new(limit: usize) -> Self {
        Self {
            limit,
            state: Mutex::new(State {
                entries: BTreeMap::new(),
                free: Vec::new(),
            }),
        }
    }

    /// 以运行时的分配身份过滤，不升级对象弱引用，也不查询提供方。
    pub(super) fn counts(&self, instance: &Arc<Mutex<Inner>>) -> ConnectionCounts {
        let instance = Arc::downgrade(instance);
        let state = self.state.lock().unwrap();
        let mut counts = ConnectionCounts::default();
        for entry in state
            .entries
            .values()
            .filter(|e| e.instance.ptr_eq(&instance))
        {
            counts.quota_used += usize::from(entry.charged);
            if entry.closing {
                counts.closing += 1;
            } else if entry.object.is_none() {
                counts.reserved += 1;
            } else if entry.charged {
                counts.active += 1;
            } else {
                counts.retained += 1;
            }
        }
        counts
    }
}
impl<T: Managed> Parent<T> {
    pub(super) fn new(table: &'static Table<T>) -> Self {
        Self {
            table,
            closed: Arc::default(),
        }
    }

    pub(super) fn reserve(&self, owner: Owner<'_>) -> Option<Reservation<T>> {
        let Owner {
            instance,
            strand,
            version,
        } = owner;
        let instance = Arc::downgrade(instance);
        let mut state = self.table.state.lock().unwrap();
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        let used = state
            .entries
            .values()
            .filter(|e| e.charged && e.strand == strand && e.instance.ptr_eq(&instance))
            .count();
        if used >= self.table.limit {
            return None;
        }
        let key = match state.free.pop() {
            Some(next) => next,
            None => {
                let mut last = LAST_SLOT.lock().unwrap();
                *last = last.checked_add(1)?;
                Key(i64::from(*last))
            }
        };
        state.entries.insert(
            key,
            Entry {
                instance,
                strand,
                version: Arc::downgrade(version),
                parent: self.closed.clone(),
                charged: true,
                closing: false,
                object: None,
            },
        );
        Some(Reservation {
            table: self.table,
            key,
        })
    }

    pub(super) fn find(&self, owner: Owner<'_>, kind: T::Kind, raw: i64) -> Option<Arc<Handle<T>>> {
        let object = {
            let state = self.table.state.lock().unwrap();
            let entry = state.entries.get(&Key(raw))?;
            if entry.closing
                || entry.strand != owner.strand
                || entry.instance.as_ptr() != Arc::as_ptr(owner.instance)
                || entry.version.as_ptr() != Arc::as_ptr(owner.version)
                || !Arc::ptr_eq(&entry.parent, &self.closed)
            {
                return None;
            }
            entry.object.as_ref()?.upgrade()?
        };
        // 提供方方法以及未命中时最后一个 Arc 的析构都可能重入。
        (object.value.kind() == kind && !object.closed()).then_some(object)
    }

    /// 提供方先禁止新操作，再标记存量和预留项。关闭回调不在表锁内执行。
    pub(super) fn revoke(&self) {
        let mut closing = Vec::new();
        {
            let mut state = self.table.state.lock().unwrap();
            if self.closed.swap(true, Ordering::AcqRel) {
                return;
            }
            for entry in state.entries.values_mut() {
                if Arc::ptr_eq(&entry.parent, &self.closed) {
                    entry.closing = true;
                    entry.charged = false;
                    if let Some(object) = &entry.object {
                        closing.push(object.clone());
                    }
                }
            }
        }
        for weak in closing {
            if let Some(object) = weak.upgrade() {
                object.close();
            }
        }
    }
}
impl<T: Managed> Table<T> {
    fn finish(&self, key: Key) {
        if let Some(entry) = self.state.lock().unwrap().entries.get_mut(&key) {
            entry.charged = false;
        }
    }
}

/// 不可复制。发布后移入 Handle，未发布时由错误或取消路径自动归还。
pub(super) struct Reservation<T: Managed> {
    table: &'static Table<T>,
    key: Key,
}

impl<T: Managed> Reservation<T> {
    /// 只捕获表和完整代号，不让迟到通知持有原对象。
    pub(super) fn on_finish(&self) -> impl FnOnce() + Send + 'static {
        let (table, key) = (self.table, self.key);
        move || table.finish(key)
    }

    pub(super) fn publish(
        self,
        scope: &Arc<Scope<T>>,
        value: T,
        authorized: impl Fn() -> bool,
    ) -> Option<Arc<Handle<T>>> {
        if !authorized() {
            value.stop();
            return None;
        }
        let (table, key) = (self.table, self.key);
        let object = Arc::new(Handle {
            value,
            closed: AtomicBool::new(false),
            scope: Arc::downgrade(scope),
            reservation: self,
        });
        let mut evicted = None;
        let published = {
            // 同时需要两把锁时，先作用域后表。两处都不在锁内释放对象。
            let mut owned = scope.0.lock().unwrap();
            let mut state = table.state.lock().unwrap();
            if !state.entries[&key].closing {
                // 长期作用域保留最近的终态，便于收完后再次读取 EOF。
                if owned.len() >= table.limit.saturating_mul(2) {
                    if let Some(i) = owned.iter().position(|h| {
                        state
                            .entries
                            .get(&h.reservation.key)
                            .is_some_and(|e| !e.charged)
                    }) {
                        evicted = Some(owned.remove(i));
                    }
                }
                owned.push(object.clone());
                state.entries.get_mut(&key).unwrap().object = Some(Arc::downgrade(&object));
                true
            } else {
                false
            }
        };
        if let Some(old) = evicted {
            old.close();
        }
        // 覆盖旧授权在撤销扫描后才预留的情形。
        if !published || !authorized() || object.closed() {
            object.close();
            return None;
        }
        Some(object)
    }
}

impl<T: Managed> Drop for Reservation<T> {
    fn drop(&mut self) {
        let mut state = self.table.state.lock().unwrap();
        state.entries.remove(&self.key);
        // 代耗尽的槽永久退役。
        if let Some(next) = self.key.0.checked_add(1 << 32) {
            state.free.push(Key(next));
        }
    }
}

/// 在途操作各持有一份 Arc。最后一份离开时先析构提供方，再释放槽。
pub(super) struct Handle<T: Managed> {
    pub(super) value: T,
    closed: AtomicBool,
    scope: Weak<Scope<T>>,
    reservation: Reservation<T>,
}

impl<T: Managed> Handle<T> {
    pub(super) fn belongs(&self, scope: &Arc<Scope<T>>) -> bool {
        self.scope.as_ptr() == Arc::as_ptr(scope)
    }

    pub(super) fn id(&self) -> i64 {
        self.reservation.key.0
    }

    pub(super) fn closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    pub(super) fn finish(&self) {
        self.reservation.table.finish(self.reservation.key);
    }

    pub(super) fn close(self: &Arc<Self>) {
        {
            let mut state = self.reservation.table.state.lock().unwrap();
            if self.closed.swap(true, Ordering::AcqRel) {
                return;
            }
            // 明确关闭和正常 EOF 都交还名额，只有后者继续提供终态。
            let entry = state.entries.get_mut(&self.reservation.key).unwrap();
            entry.charged = false;
            entry.closing = true;
        }
        let removed = self.scope.upgrade().and_then(|scope| {
            let mut owned = scope.0.lock().unwrap();
            let i = owned.iter().position(|h| Arc::ptr_eq(h, self))?;
            Some(owned.remove(i))
        });
        drop(removed);
        self.value.stop();
    }
}

/// 一次调用及其分支共享强引用。作用域退出时即使还有在途请求也要发起停止。
pub(super) struct Scope<T: Managed>(Mutex<Vec<Arc<Handle<T>>>>);

impl<T: Managed> Default for Scope<T> {
    fn default() -> Self {
        Self(Mutex::new(Vec::new()))
    }
}

impl<T: Managed> Drop for Scope<T> {
    fn drop(&mut self) {
        for object in self.0.get_mut().unwrap() {
            object.close();
        }
    }
}
