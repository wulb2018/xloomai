//! 开着的连接（net.md 第 5、6 节）：归哪根线、归哪次调用，编号怎么找到它。
use super::*;
use std::sync::atomic::AtomicBool;

/// 一根线同时最多开着这么多。
const MOST: usize = 64;

/// 哪个运行时里的哪根线。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Owner(usize, StrandId);
impl Owner {
    pub(super) fn of(vm: &Vm) -> Self {
        Self(Arc::as_ptr(&vm.inner) as usize, vm.id)
    }
}

struct Entry {
    owner: Owner,
    /// 还连着。收完的、断了的不算在 `MOST` 里。
    open: bool,
    line: std::sync::Weak<Line>,
}

static ENTRIES: Mutex<BTreeMap<i64, Entry>> = Mutex::new(BTreeMap::new());

/// 一个名额，也是编号。
pub(super) struct Seat(i64);
impl Seat {
    pub(super) fn take(owner: Owner) -> Option<Self> {
        static NEXT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);
        let mut all = ENTRIES.lock().unwrap();
        if all.values().filter(|e| e.open && e.owner == owner).count() >= MOST {
            return None;
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let line = std::sync::Weak::new();
        let open = true;
        all.insert(id, Entry { owner, open, line });
        Some(Self(id))
    }
    pub(super) fn id(&self) -> i64 {
        self.0
    }
}
/// 连接没有了，名额让出来，编号还认得。
pub(super) fn vacate(id: i64) {
    if let Some(e) = ENTRIES.lock().unwrap().get_mut(&id) {
        e.open = false
    }
}
impl Drop for Seat {
    fn drop(&mut self) {
        ENTRIES.lock().unwrap().remove(&self.0);
    }
}

pub(super) enum Kind {
    Live(live::Flow),
    Socket(socket::Socket),
}

/// 一个连接。它的调用结束、`close` 以后，还在等它的 `next` 得到 `closed`。
pub(super) struct Line {
    pub kind: Kind,
    closed: AtomicBool,
    pub seat: Seat,
}
impl Line {
    /// 别的线的编号、已经不在的编号都找不到。
    pub(super) fn find(owner: Owner, id: i64) -> Option<Arc<Self>> {
        let all = ENTRIES.lock().unwrap();
        let line = all.get(&id).filter(|e| e.owner == owner)?.line.upgrade();
        drop(all);
        line.filter(|line| !line.closed())
    }
    pub(super) fn closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }
    pub(super) fn close(&self) {
        self.closed.store(true, Ordering::Release);
        vacate(self.seat.id());
        match &self.kind {
            Kind::Live(flow) => flow.stop(),
            Kind::Socket(socket) => socket.stop(),
        }
    }
    fn open(&self) -> bool {
        let all = ENTRIES.lock().unwrap();
        all.get(&self.seat.0).is_some_and(|e| e.open)
    }
}

/// 一次调用打开的连接，它的分支、`pay` 共用一份。调用结束时全部关掉。
#[derive(Clone, Default)]
pub(in crate::runtime::v5) struct Lines(Arc<Opened>);
#[derive(Default)]
struct Opened(Mutex<Vec<Arc<Line>>>);
impl Lines {
    pub(super) fn add(&self, seat: Seat, kind: Kind) -> i64 {
        let id = seat.0;
        let line = Arc::new(Line {
            kind,
            closed: AtomicBool::new(false),
            seat,
        });
        if let Some(e) = ENTRIES.lock().unwrap().get_mut(&id) {
            e.line = Arc::downgrade(&line)
        }
        let mut mine = self.0 .0.lock().unwrap();
        // 一直不结束的调用可以开很多次。收完的只留着最近几个，它们的 `next` 还要返回 `none`。
        if mine.len() >= 2 * MOST {
            if let Some(i) = mine.iter().position(|line| !line.open()) {
                mine.remove(i);
            }
        }
        mine.push(line);
        id
    }
    pub(super) fn close(&self, line: &Arc<Line>) {
        line.close();
        self.0 .0.lock().unwrap().retain(|l| !Arc::ptr_eq(l, line))
    }
}
impl Drop for Opened {
    fn drop(&mut self) {
        for line in self.0.get_mut().unwrap() {
            line.close()
        }
    }
}

/// 已经从连接上取下来、还没有交到程序手里的内容。等它的时候到了时限、被取消，就还回去，下一次 `next` 再给。
pub(in crate::runtime::v5) struct Receipt(Option<Box<dyn FnOnce() + Send>>);
impl Receipt {
    pub(super) fn new(put_back: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(put_back)))
    }
    pub(in crate::runtime::v5) fn accept(mut self) {
        self.0 = None
    }
}
impl Drop for Receipt {
    fn drop(&mut self) {
        if let Some(put_back) = self.0.take() {
            put_back()
        }
    }
}
