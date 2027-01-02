//! 每个运行时一份。申请新块时一起检查额度和更新用量。
//! 撤销期间，这个运行时的所有线只计数，最后一次撤销结束后恢复上限。
//! Rust 宿主的 Owner 仍只计数，不拒绝申请。存盘副本独立计数且不限额，
//! 避免线用掉一半以上额度时无法保存。检查回收情况时两份一起看。
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

pub(crate) struct Meter {
    live: Arc<AtomicUsize>,
    limit: AtomicUsize,
    undoing: AtomicUsize,
    copies: Option<Arc<Meter>>,
}

#[must_use]
pub(crate) struct Undoing(Arc<Meter>);

impl Drop for Undoing {
    fn drop(&mut self) {
        self.0.undoing.fetch_sub(1, Relaxed);
    }
}

impl Meter {
    pub fn new() -> Arc<Self> {
        let make = |copies| {
            Arc::new(Self {
                live: Arc::new(AtomicUsize::new(0)),
                limit: AtomicUsize::new(usize::MAX),
                undoing: AtomicUsize::new(0),
                copies,
            })
        };
        make(Some(make(None)))
    }

    pub fn undoing(self: &Arc<Self>) -> Undoing {
        self.undoing.fetch_add(1, Relaxed);
        Undoing(self.clone())
    }

    pub fn take(&self, n: usize) -> Result<(), String> {
        let mut limit = usize::MAX;
        let result = self.live.fetch_update(Relaxed, Relaxed, |used| {
            limit = self.limit.load(Relaxed);
            let total = used.checked_add(n)?;
            (total <= limit || self.undoing.load(Relaxed) != 0).then_some(total)
        });
        if result.is_ok() {
            return Ok(());
        }
        if limit == usize::MAX {
            return Err("the strand is out of memory".into());
        }
        const MIB: usize = 1 << 20;
        let size = if limit % MIB == 0 {
            (limit / MIB).to_string()
        } else {
            format!("{:.1}", limit as f64 / MIB as f64)
        };
        Err(format!(
            "the strand is out of memory: all strands together may use {size} MiB (--memory)"
        ))
    }

    pub fn give(&self, n: usize) {
        self.live.fetch_sub(n, Relaxed);
    }

    pub fn counter(&self) -> Arc<AtomicUsize> {
        self.live.clone()
    }

    pub fn copies(&self) -> Arc<Meter> {
        self.copies
            .as_ref()
            .expect("only the runtime makes snapshots")
            .clone()
    }

    pub fn set_limit(&self, n: usize) {
        self.limit.store(n, Relaxed);
    }

    pub fn live(&self) -> usize {
        self.live
            .load(Relaxed)
            .saturating_add(self.copies.as_ref().map_or(0, |m| m.live()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_resumes_after_the_last_undo() {
        let meter = Meter::new();
        meter.set_limit(8);
        meter.take(7).unwrap();
        assert!(meter.take(2).is_err());
        meter.take(1).unwrap();

        let first = meter.undoing();
        let second = meter.undoing();
        meter.take(4).unwrap();
        drop(first);
        meter.take(4).unwrap();
        assert!(meter.take(usize::MAX).is_err());
        assert_eq!(meter.live(), 16);

        drop(second);
        assert!(meter.take(1).is_err());
        meter.give(9);
        meter.take(1).unwrap();
        assert_eq!(meter.live(), 8);
        meter.give(8);
    }

    #[test]
    fn quota_returns_after_failure_and_copies_do_not_consume_it() {
        let meter = Meter::new();
        meter.set_limit(1536 << 10);
        meter.copies().take(2 << 20).unwrap();
        meter.counter().fetch_add(1, Relaxed);
        assert!(meter.take(1536 << 10).unwrap_err().contains("1.5 MiB"));
        meter.take((1536 << 10) - 1).unwrap();
        assert!(meter.take(usize::MAX).is_err());
        assert_eq!(meter.live(), 3584 << 10);
        meter.give(1536 << 10);
        meter.copies().give(2 << 20);
        assert_eq!(meter.live(), 0);
    }
}
