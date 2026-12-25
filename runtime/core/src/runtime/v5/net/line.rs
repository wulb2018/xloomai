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

/// 对外仍是正 I64。低 32 位为槽号，高 31 位为代。回调必须带完整的代。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Key(i64);

struct Table {
    entries: BTreeMap<Key, Entry>,
    free: Vec<Key>,
    last: u32,
}

static TABLE: Mutex<Table> = Mutex::new(Table {
    entries: BTreeMap::new(),
    free: Vec::new(),
    last: 0,
});

/// 一个名额，也是编号。
pub(super) struct Seat(Key);
impl Seat {
    pub(super) fn take(owner: Owner) -> Option<Self> {
        let mut table = TABLE.lock().unwrap();
        if table
            .entries
            .values()
            .filter(|e| e.open && e.owner == owner)
            .count()
            >= MOST
        {
            return None;
        }
        let id = match table.free.pop() {
            Some(next) => next,
            None => {
                table.last = table.last.checked_add(1)?;
                Key(i64::from(table.last))
            }
        };
        let line = std::sync::Weak::new();
        let open = true;
        table.entries.insert(id, Entry { owner, open, line });
        Some(Self(id))
    }
    pub(super) fn id(&self) -> Key {
        self.0
    }
}
/// 连接没有了，名额让出来，编号还认得。
pub(super) fn vacate(id: Key) {
    if let Some(e) = TABLE.lock().unwrap().entries.get_mut(&id) {
        e.open = false
    }
}
impl Drop for Seat {
    fn drop(&mut self) {
        let mut table = TABLE.lock().unwrap();
        let Key(raw) = self.0;
        table.entries.remove(&self.0);
        // 代用完就永久退役，绝不回绕。
        if let Some(next) = raw.checked_add(1 << 32) {
            table.free.push(Key(next));
        }
    }
}

pub(super) enum Kind {
    Live(live::Flow),
    Socket(socket::Socket),
}

pub(super) enum Resource {
    Live(i64),
    Socket(i64),
}

pub(super) fn revoke(runtime: usize) {
    // 只复制弱引用。停止提供方、唤醒调用和析构都在表锁外进行。
    let lines: Vec<_> = TABLE
        .lock()
        .unwrap()
        .entries
        .values()
        .filter(|e| e.owner.0 == runtime)
        .map(|e| e.line.clone())
        .collect();
    for weak in lines {
        if let Some(line) = weak.upgrade() {
            line.close();
        }
    }
}

/// 一个连接。它的调用结束、`close` 以后，还在等它的 `next` 得到 `closed`。
pub(super) struct Line {
    pub kind: Kind,
    closed: AtomicBool,
    opened: std::sync::Weak<Opened>,
    pub seat: Seat,
}
impl Line {
    /// 别的线的编号、已经不在的编号都找不到。
    pub(super) fn find(owner: Owner, resource: Resource) -> Option<Arc<Self>> {
        let key = match resource {
            Resource::Live(id) | Resource::Socket(id) => Key(id),
        };
        // 离开表锁后再检查种类。最后一个 Arc 析构时 Seat 也要取表锁。
        let line = TABLE
            .lock()
            .unwrap()
            .entries
            .get(&key)
            .filter(|e| e.owner == owner)?
            .line
            .upgrade()?;
        match (resource, &line.kind) {
            (Resource::Live(_), Kind::Live(_)) | (Resource::Socket(_), Kind::Socket(_))
                if !line.closed() =>
            {
                Some(line)
            }
            _ => None,
        }
    }
    pub(super) fn closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }
    pub(super) fn close(self: &Arc<Self>) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        vacate(self.seat.id());
        match &self.kind {
            Kind::Live(flow) => flow.stop(),
            Kind::Socket(socket) => socket.stop(),
        }
        // 同线的另一调用也能关。解除打开方的持有，在途操作各自持有 Arc。
        if let Some(opened) = self.opened.upgrade() {
            opened.0.lock().unwrap().retain(|l| !Arc::ptr_eq(l, self));
        }
    }
    fn open(&self) -> bool {
        TABLE
            .lock()
            .unwrap()
            .entries
            .get(&self.seat.id())
            .is_some_and(|e| e.open)
    }
}

/// 一次调用打开的连接，它的分支、`pay` 共用一份。调用结束时全部关掉。
#[derive(Clone, Default)]
pub(in crate::runtime::v5) struct Lines(Arc<Opened>);
#[derive(Default)]
struct Opened(Mutex<Vec<Arc<Line>>>);
impl Lines {
    pub(super) fn add(&self, seat: Seat, kind: Kind, permit: &Permit) -> Option<i64> {
        let id = seat.id();
        let line = Arc::new(Line {
            kind,
            closed: AtomicBool::new(false),
            opened: Arc::downgrade(&self.0),
            seat,
        });
        let mut mine = self.0 .0.lock().unwrap();
        // 一直不结束的调用可以开很多次。收完的只留着最近几个，它们的 `next` 还要返回 `none`。
        if mine.len() >= 2 * MOST {
            if let Some(i) = mine.iter().position(|line| !line.open()) {
                mine.remove(i);
            }
        }
        mine.push(line.clone());
        TABLE.lock().unwrap().entries.get_mut(&id).unwrap().line = Arc::downgrade(&line);
        drop(mine);
        // 先发布再核验。撤销要么扫描到它，要么这里负责关闭刚刚连上的旧请求。
        if permit.revoked() {
            line.close();
            return None;
        }
        Some(id.0)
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
