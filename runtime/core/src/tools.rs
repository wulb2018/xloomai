//! 工具表：一张"可交换"的登记表（论文 3.4.2：每次登记占用自己的条目，互不干扰）。
//!
//! 同一次激活的工具共用 FIFO 队列。织入完成时同时发布，拆出前停止接收调用，
//! 等当前调用结束后才执行逆操作并释放代码页。
//!
//! 过期保护：每次登记都分配一个新的代际号。模型看到的是一份带代际号的目录快照（[`ToolRef`]），
//! 执行时若该工具已被注销或重新登记过——无论是代码换了版本，还是它依赖的提供方变了、
//! 导致所属线被拆下又重新激活——按句柄调用都会显式得到 [`CallError::Stale`]，
//! 而不会悄悄落到新版本或新对象上。
//!
//! 每次调用都在故障保护下进行：工具出故障时该条目立即停用，故障记入队列，
//! 由编排线程在下一次 `settle` 时处理（把出错的线拆掉）。

use crate::guard::{self, Fault};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use x_abi::{ApplyFn, DraftFn, DraftOut, ToolFn, OK};
use x_execution::{CallQueue, QueueError};

/// 草稿缓冲区大小（R1 固定）。
pub const DRAFT_CAP: usize = 64 * 1024;

#[derive(Clone, Copy)]
enum Kind {
    /// 普通工具：调用即生效。
    Call(ToolFn),
    /// 先出草稿、凭许可提交的工具。
    Offer { draft: DraftFn, apply: ApplyFn },
}

struct Entry {
    kind: Kind,
    data: *mut c_void,
    owner: u64,
    gen: u64,
    calls: Arc<CallQueue>,
}

// 只有持有本次激活的执行权时才能访问线的代码和数据，拆出会等执行权释放。
unsafe impl Send for Entry {}
unsafe impl Sync for Entry {}

/// 目录快照里的一项：工具名 + 登记代际号 + 所属线。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRef {
    pub name: String,
    pub gen: u64,
    pub owner: u64,
    /// 是否是 offer：只能先 `preview`，再凭许可 `commit`，不能直接调用。
    pub offer: bool,
}

#[derive(Debug, Clone)]
pub enum CallError {
    /// 没有这个工具（从未登记或已注销）。
    Missing,
    /// 句柄已过期：快照之后该工具被注销（`current` 为 None）或重新登记（新的代际号）。
    Stale {
        name: String,
        seen: u64,
        current: Option<u64>,
    },
    /// 这个工具之前出过故障，已停用，等待其线被拆除。
    Poisoned,
    /// 本次调用发生故障。
    Fault(Fault),
    /// 这是一个 offer，不能直接调用：先出草稿，再凭许可提交。
    NeedsPermit,
    /// 这是普通工具，没有草稿可出。
    NotOffer,
    /// 线拒绝出草稿（返回码）。
    Rejected(i32),
}

#[derive(Default)]
pub struct ToolTable {
    entries: RwLock<HashMap<String, Arc<Entry>>>,
    faults: Mutex<Vec<(u64, Fault)>>,
    has_faults: AtomicBool,
}

impl ToolTable {
    pub(crate) fn insert(
        &self,
        name: &str,
        f: ToolFn,
        data: *mut c_void,
        owner: u64,
        calls: Arc<CallQueue>,
    ) -> bool {
        self.insert_kind(name, Kind::Call(f), data, owner, calls)
    }

    pub(crate) fn insert_offer(
        &self,
        name: &str,
        draft: DraftFn,
        apply: ApplyFn,
        data: *mut c_void,
        owner: u64,
        calls: Arc<CallQueue>,
    ) -> bool {
        self.insert_kind(name, Kind::Offer { draft, apply }, data, owner, calls)
    }

    fn insert_kind(
        &self,
        name: &str,
        kind: Kind,
        data: *mut c_void,
        owner: u64,
        calls: Arc<CallQueue>,
    ) -> bool {
        let mut map = self.entries.write().unwrap();
        if map.contains_key(name) {
            return false;
        }
        // 快照可能被传给别的运行时，代际号必须跨工具表唯一。
        static NEXT_GEN: AtomicU64 = AtomicU64::new(1);
        let gen = NEXT_GEN.fetch_add(1, Ordering::Relaxed);
        let entry = Entry {
            kind,
            data,
            owner,
            gen,
            calls,
        };
        map.insert(name.to_string(), Arc::new(entry));
        true
    }

    /// 调用工具；不存在、已停用或本次出故障时返回 None。
    pub fn call(&self, name: &str, arg: i64) -> Option<i64> {
        self.try_call(name, arg).ok()
    }

    pub fn try_call(&self, name: &str, arg: i64) -> Result<i64, CallError> {
        self.invoke(name, None, arg)
    }

    /// 按快照句柄调用：只有当该工具仍是快照时的那一次登记才执行。
    pub fn call_ref(&self, tool: &ToolRef, arg: i64) -> Result<i64, CallError> {
        self.invoke(&tool.name, Some(tool.gen), arg)
    }

    /// 当前工具目录的快照（按名字排序）。
    pub fn snapshot(&self) -> Vec<ToolRef> {
        let mut v: Vec<ToolRef> = self
            .entries
            .read()
            .unwrap()
            .iter()
            .filter(|(_, e)| e.calls.is_open())
            .map(|(name, e)| ToolRef {
                name: name.clone(),
                gen: e.gen,
                owner: e.owner,
                offer: matches!(e.kind, Kind::Offer { .. }),
            })
            .collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }

    fn invoke(&self, name: &str, seen: Option<u64>, arg: i64) -> Result<i64, CallError> {
        self.run(name, seen, |entry| match entry.kind {
            Kind::Call(f) => Ok(f(entry.data, arg)),
            Kind::Offer { .. } => Err(CallError::NeedsPermit),
        })
    }

    /// 出草稿：按快照句柄执行 offer 的草稿函数，返回（依据的修订号, 草稿字节）。
    pub fn draft(&self, tool: &ToolRef, arg: i64) -> Result<(u64, Vec<u8>), CallError> {
        let mut buf = vec![0u8; DRAFT_CAP];
        let mut out = DraftOut {
            basis: 0,
            buf: buf.as_mut_ptr(),
            cap: DRAFT_CAP,
            len: 0,
        };
        let rc = self.run(&tool.name, Some(tool.gen), |entry| match entry.kind {
            Kind::Offer { draft, .. } => Ok(draft(entry.data, arg, &mut out)),
            Kind::Call(_) => Err(CallError::NotOffer),
        })?;
        if rc != OK {
            return Err(CallError::Rejected(rc));
        }
        if out.len > DRAFT_CAP {
            return Err(CallError::Rejected(x_abi::ERR_OOM));
        }
        buf.truncate(out.len);
        Ok((out.basis, buf))
    }

    /// 提交：仅当工具仍是第 `gen` 代时，把草稿原样交给 offer 的提交函数。
    /// 检查代际号与执行提交之间工具被钉住（在途计数），不会换代也不会卸载。
    pub fn apply(&self, name: &str, gen: u64, basis: u64, bytes: &[u8]) -> Result<i64, CallError> {
        self.run(name, Some(gen), |entry| match entry.kind {
            Kind::Offer { apply, .. } => Ok(apply(entry.data, basis, bytes.as_ptr(), bytes.len())),
            Kind::Call(_) => Err(CallError::NotOffer),
        })
    }

    /// 某个工具当前的代际号。
    pub fn current_gen(&self, name: &str) -> Option<u64> {
        self.entries
            .read()
            .unwrap()
            .get(name)
            .filter(|e| e.calls.is_open())
            .map(|e| e.gen)
    }

    /// 只复制条目，排队前释放目录锁；`seen` 给出时代际号必须一致。
    fn acquire(&self, name: &str, seen: Option<u64>) -> Result<Arc<Entry>, CallError> {
        let map = self.entries.read().unwrap();
        let e = match (map.get(name), seen) {
            (Some(e), Some(g)) if e.gen != g => {
                return Err(CallError::Stale {
                    name: name.into(),
                    seen: g,
                    current: Some(e.gen),
                })
            }
            (Some(e), _) => e.clone(),
            (None, Some(g)) => {
                return Err(CallError::Stale {
                    name: name.into(),
                    seen: g,
                    current: None,
                })
            }
            (None, None) => return Err(CallError::Missing),
        };
        Ok(e)
    }

    fn run<R>(
        &self,
        name: &str,
        seen: Option<u64>,
        f: impl FnOnce(&Entry) -> Result<R, CallError>,
    ) -> Result<R, CallError> {
        let entry = self.acquire(name, seen)?;
        let turn = entry.calls.enter().map_err(|e| match (e, seen) {
            (QueueError::Poisoned, _) => CallError::Poisoned,
            (_, None) => CallError::Missing,
            (_, Some(seen)) => CallError::Stale {
                name: name.into(),
                seen,
                current: self.current_gen(name),
            },
        })?;
        guard::call(|| f(&entry)).map_err(|fault| {
            turn.poison();
            self.faults
                .lock()
                .unwrap()
                .push((entry.owner, fault.clone()));
            self.has_faults.store(true, Ordering::Release);
            CallError::Fault(fault)
        })?
    }

    /// 取走积压的故障：(工具所属线, 故障)。
    pub fn take_faults(&self) -> Vec<(u64, Fault)> {
        if !self.has_faults.swap(false, Ordering::AcqRel) {
            return Vec::new();
        }
        std::mem::take(&mut *self.faults.lock().unwrap())
    }

    /// 编排方已关闭整根线的调用队列并等待在途调用结束。
    pub(crate) fn remove(&self, name: &str) {
        self.entries.write().unwrap().remove(name);
    }

    pub fn len(&self) -> usize {
        self.entries
            .read()
            .unwrap()
            .values()
            .filter(|e| e.calls.is_open())
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn names(&self) -> Vec<String> {
        self.snapshot().into_iter().map(|t| t.name).collect()
    }
}
