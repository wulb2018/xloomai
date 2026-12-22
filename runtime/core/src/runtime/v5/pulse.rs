//! 让循环停得下来（xir.md 8.5）。生成的代码每圈看一眼 `Host::tick`。有线代码在执行时，
//! 一个线程隔一会儿把它置成 1，正在循环的代码就来调用 `loop`，由执行它的线程自己查要不要停。
use super::*;
use std::sync::atomic::{fence, AtomicU32};
use std::sync::OnceLock;
use std::thread::{self, Thread};

/// 隔多久问一次。
const PERIOD: Duration = Duration::from_millis(20);
/// 这么多次没有遇到正在执行的线代码，就歇着，等下一次执行来叫醒。
const IDLE: u32 = 50;

/// 每个线程一份，它执行线代码时交出去的宿主表。
struct Desk {
    host: abi::Host,
    taken: AtomicBool,
    busy: AtomicBool,
}

/// 用过的留给以后的线程，不释放。
static DESKS: Mutex<Vec<&'static Desk>> = Mutex::new(Vec::new());
static ASLEEP: AtomicBool = AtomicBool::new(true);

struct Seat(&'static Desk);
impl Seat {
    fn take() -> Self {
        let mut desks = DESKS.lock().unwrap();
        let free = desks.iter().find(|d| !d.taken.load(Ordering::Relaxed));
        let desk = free.copied().unwrap_or_else(|| {
            let desk = Box::leak(Box::new(Desk {
                host: abi::Host {
                    dispatch,
                    tick: AtomicU32::new(0),
                },
                taken: AtomicBool::new(false),
                busy: AtomicBool::new(false),
            }));
            desks.push(desk);
            desk
        });
        desk.taken.store(true, Ordering::Relaxed);
        Self(desk)
    }
}
impl Drop for Seat {
    fn drop(&mut self) {
        let _desks = DESKS.lock().unwrap();
        self.0.taken.store(false, Ordering::Relaxed);
    }
}
thread_local! { static SEAT: Seat = Seat::take(); }

/// 存在期间，这个线程在执行线代码。可以嵌套。
pub(super) struct Running {
    desk: &'static Desk,
    outer: bool,
}
impl Running {
    pub(super) fn enter() -> Self {
        let desk = SEAT.with(|s| s.0);
        let outer = desk.busy.load(Ordering::Relaxed);
        if !outer {
            desk.busy.store(true, Ordering::Relaxed);
            // 和 `watch` 睡下时配对：要么它看见 `busy`，要么这里看见它睡着了。
            fence(Ordering::SeqCst);
            if ASLEEP.load(Ordering::Relaxed) {
                wake()
            }
        }
        Self { desk, outer }
    }
    pub(super) fn host(&self) -> *mut abi::Host {
        std::ptr::from_ref(&self.desk.host).cast_mut()
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        self.desk.busy.store(self.outer, Ordering::Relaxed)
    }
}

/// 问过了，过一会儿再问。
pub(super) fn answered() {
    SEAT.with(|s| s.0.host.tick.store(0, Ordering::Relaxed));
    x_execution::scheduler::busy();
}

fn wake() {
    static WATCH: OnceLock<Option<Thread>> = OnceLock::new();
    if ASLEEP.swap(false, Ordering::AcqRel) {
        let start = || thread::Builder::new().name("x-pulse".into()).spawn(watch);
        let thread = WATCH.get_or_init(|| Some(start().ok()?.thread().clone()));
        thread.iter().for_each(Thread::unpark);
    }
}

fn nudge() -> bool {
    let desks = DESKS.lock().unwrap();
    let mut busy = desks.iter().filter(|d| d.busy.load(Ordering::Relaxed));
    busy.by_ref()
        .map(|d| d.host.tick.store(1, Ordering::Relaxed))
        .count()
        > 0
}

fn watch() {
    let mut idle = 0;
    loop {
        thread::sleep(PERIOD);
        idle = if nudge() { 0 } else { idle + 1 };
        if idle < IDLE {
            continue;
        }
        ASLEEP.store(true, Ordering::Relaxed);
        fence(Ordering::SeqCst);
        if nudge() {
            ASLEEP.store(false, Ordering::Relaxed);
        }
        while ASLEEP.load(Ordering::Acquire) {
            thread::park()
        }
        idle = 0;
    }
}
