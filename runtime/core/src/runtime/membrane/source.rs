//! 一块共享内存的来去（xir.md 7.4）。每块由一个系统线程看着：
//! 不在时隔一会儿找一次，在的时候等变化，创建者离开后等宿主放开，再重新找。
//!
//! 线把它当作依赖的提供方。每次出现换一个新编号，旧编号从此不再有效，
//! 于是停用、退出 `during` 和重新激活都沿用接口依赖的规则。
use crate::wake::Wakeups;
use crate::StrandId;
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use x_execution::Watchers;
use x_membrane::{Segment, Watch};

/// 系统不会通知“某个名字出现了”，只能定期去找。
const LOOK: Duration = Duration::from_millis(200);
/// 写入方可能写完、还没通知就崩溃，创建者也可能突然结束，所以至少每秒看一次。
const RECHECK: Duration = Duration::from_secs(1);
/// 监听的名额用完时，改为定期比较变更次数。
const FALLBACK: Duration = Duration::from_millis(20);
/// 和线的编号错开。
const FIRST: StrandId = 1 << 63;
/// 由宿主直接提供的膜和接口，一直都在。
pub(crate) const HOST: StrandId = FIRST - 1;

#[derive(Default)]
struct Link {
    /// 创建者离开后还留着，等用它的线都停下才放开，复原也写在它上面。
    segment: Option<Arc<Segment>>,
    /// 0 表示不在。
    id: StrandId,
    /// 最近一次出现时的编号。
    last: StrandId,
    stop: bool,
    /// 名字存在但打不开的原因。`told` 防止重复报告。
    problem: Option<String>,
    told: bool,
}

struct Shared {
    name: String,
    link: Mutex<Link>,
    changed: Condvar,
    watchers: Watchers,
    wakeups: Arc<Wakeups>,
}

pub(crate) struct Source {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Source {
    /// 名字存在但格式不符等情况在这里就报错，免得线一直等一块永远打不开的内存。
    pub(super) fn new(name: String, wakeups: Arc<Wakeups>) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            name,
            link: Default::default(),
            changed: Condvar::new(),
            watchers: Watchers::default(),
            wakeups,
        });
        shared.find()?;
        let thread = {
            let shared = shared.clone();
            thread::Builder::new()
                .name("x-membrane".into())
                .spawn(move || shared.run())
                .map_err(|e| format!("cannot start the membrane listener thread: {e}"))?
        };
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }
    pub(crate) fn name(&self) -> &str {
        &self.shared.name
    }
    /// 现在的编号，不在时为空。
    pub(crate) fn present(&self) -> Option<StrandId> {
        let id = self.shared.link.lock().unwrap().id;
        (id != 0).then_some(id)
    }
    pub(super) fn watchers(&self) -> &Watchers {
        &self.shared.watchers
    }
    pub(super) fn segment(&self) -> Result<Arc<Segment>, String> {
        let link = self.shared.link.lock().unwrap();
        link.segment
            .clone()
            .ok_or_else(|| format!("shared region {} is missing", self.shared.name))
    }
    /// 创建者已经离开，并且没有线再用它，就关掉，好让创建者重新创建。
    pub(super) fn release(&self, used: impl Fn(StrandId) -> bool) {
        let mut s = self.shared.link.lock().unwrap();
        if s.id == 0 && s.segment.is_some() && !used(s.last) {
            let old = s.segment.take();
            drop(s);
            drop(old);
            self.shared.changed.notify_all();
        }
    }
    /// 还没有报告过的打开失败。
    pub(super) fn problem(&self) -> Option<String> {
        let mut s = self.shared.link.lock().unwrap();
        if std::mem::replace(&mut s.told, true) {
            return None;
        }
        s.problem.clone()
    }
}

impl Drop for Source {
    /// 等监听线程放开共享区，返回后创建者就能重新创建。
    fn drop(&mut self) {
        {
            let mut s = self.shared.link.lock().unwrap();
            s.stop = true;
            if let Some(segment) = &s.segment {
                segment.cancel_waits()
            }
        }
        self.shared.changed.notify_all();
        let thread = self.thread.take().unwrap();
        // 被叫醒的一方可能是最后一个持有者，那时就在监听线程自己上面。
        if thread.thread().id() != thread::current().id() {
            let _ = thread.join();
        }
    }
}

impl Shared {
    /// 创建者在就打开，返回是否找到。
    fn find(&self) -> Result<bool, String> {
        static NEXT: AtomicU64 = AtomicU64::new(FIRST);
        let Some(segment) = Segment::open_live(&self.name, true)? else {
            return Ok(false);
        };
        let mut s = self.link.lock().unwrap();
        s.segment = Some(Arc::new(segment));
        s.id = NEXT.fetch_add(1, Ordering::Relaxed);
        s.last = s.id;
        s.problem = None;
        s.told = true;
        Ok(true)
    }

    fn run(&self) {
        loop {
            let s = self.link.lock().unwrap();
            if s.stop {
                return;
            }
            if let Some(segment) = s.segment.clone().filter(|_| s.id != 0) {
                drop(s);
                if self.follow(&segment) {
                    self.link.lock().unwrap().id = 0;
                    self.wakeups.notify();
                }
                continue;
            }
            if s.segment.is_some() {
                // 用它的线还没有都停下。
                drop(self.changed.wait(s).unwrap());
                continue;
            }
            drop(self.changed.wait_timeout(s, LOOK).unwrap());
            match self.find() {
                Ok(true) => self.wakeups.notify(),
                Ok(false) => {}
                Err(e) => self.report(e),
            }
        }
    }

    fn report(&self, problem: String) {
        let mut s = self.link.lock().unwrap();
        if s.problem.as_ref() != Some(&problem) {
            s.problem = Some(problem);
            s.told = false;
            drop(s);
            self.wakeups.notify()
        }
    }

    /// 有变化就叫醒等待的一方。返回 `true` 表示创建者已经离开。
    fn follow(&self, segment: &Arc<Segment>) -> bool {
        let watch = segment.watch().ok();
        let mut checked = Instant::now();
        loop {
            let seen = segment.changes();
            // 登记和读计数之前的变化由这次比较看到。
            self.watchers.wake();
            if self.link.lock().unwrap().stop {
                return false;
            }
            if segment.closed() {
                return true;
            }
            if checked.elapsed() >= RECHECK {
                if segment.abandoned() {
                    return true;
                }
                checked = Instant::now();
            }
            self.sleep(watch.as_ref(), segment, seen);
        }
    }

    fn sleep(&self, watch: Option<&Watch>, segment: &Segment, seen: u32) {
        if watch.is_some_and(|w| w.wait(seen, RECHECK).is_ok()) {
            return;
        }
        let mut s = self.link.lock().unwrap();
        let end = Instant::now() + RECHECK;
        while !s.stop && segment.changes() == seen && Instant::now() < end {
            s = self.changed.wait_timeout(s, FALLBACK).unwrap().0;
        }
    }
}
