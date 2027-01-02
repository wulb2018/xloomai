//! `keep` 存盘。目录里一根线一个文件，内容和换线时交接的一样：名字、类型、结构文本和值。
//! 在线交出执行权的时候复制一份，编码和写文件放在单独的线程上，不耽误调用。
use super::*;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::sync::{OnceLock, Weak};
use std::thread::{JoinHandle, Thread};

const TITLE: &[u8] = b"x.keep 1\n";
/// 隔多久看一次有没有要存的。
const PERIOD: Duration = Duration::from_millis(250);
/// 没存成时，隔这么久再试。
const RETRY: Duration = Duration::from_secs(2);

/// 一根线在内存里的一份。
#[derive(Default)]
struct Shelf {
    /// 从哪个队列取的，取的时候它交出过几次执行权。
    taken: (Weak<CallQueue>, u64),
    /// 已经在排队等着取。
    asked: bool,
    at: Option<Instant>,
    cost: Duration,
    /// 取出来还没写的。
    fresh: Option<Arc<Snapshot>>,
    /// 文件现在的内容的摘要。
    digest: String,
    /// 上次没存成的时间和原因。
    failed: Option<(Instant, String)>,
}

pub(in crate::runtime) struct Store {
    dir: PathBuf,
    require_existing: bool,
    inner: Weak<Mutex<Inner>>,
    wakeups: Arc<Wakeups>,
    shelves: Mutex<BTreeMap<String, Shelf>>,
    /// 一次只有一个线程写文件。
    disk: Mutex<()>,
    /// 定时存盘的线程。排队去取的取到以后叫它马上写，不用等下一轮。
    saver: OnceLock<Thread>,
    taken: AtomicBool,
    stopping: AtomicBool,
    /// 占着目录，进程结束时系统会放开。
    _lock: File,
}

/// 锁住目录里的一个空文件。锁不跟着文件走，复制出来的目录照常能用。
fn lock(dir: &Path) -> Result<File, String> {
    let path = dir.join("lock");
    let mut options = File::options();
    options.create(true).truncate(false).write(true);
    // 不许别人再打开来写，但是可以读，所以运行时也能复制整个目录。
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1);
    let busy = || format!("{} is in use by another host", dir.display());
    let failed = |e| format!("cannot use {}: {e}", dir.display());
    let try_lock = || -> Result<Option<File>, String> {
        let file = match options.open(&path) {
            Err(e) if cfg!(windows) && e.raw_os_error() == Some(32) => return Ok(None),
            file => file.map_err(failed)?,
        };
        #[cfg(unix)]
        match file.try_lock() {
            Err(fs::TryLockError::WouldBlock) => return Ok(None),
            locked => locked.map_err(|e| failed(e.into()))?,
        }
        Ok(Some(file))
    };
    // 上一个宿主回答完 stop，进程可能还差一点才结束。
    let end = Instant::now() + Duration::from_secs(2);
    loop {
        match try_lock()? {
            Some(file) => return Ok(file),
            None if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
            None => return Err(busy()),
        }
    }
}

fn part(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u64).to_le_bytes());
    out.extend(bytes);
}
fn next<'a>(rest: &mut &'a [u8]) -> Result<&'a [u8], String> {
    let (len, tail) = rest
        .split_first_chunk::<8>()
        .ok_or("the content is not complete")?;
    let len = usize::try_from(u64::from_le_bytes(*len)).unwrap_or(usize::MAX);
    let (bytes, tail) = tail
        .split_at_checked(len)
        .ok_or("the content is not complete")?;
    *rest = tail;
    Ok(bytes)
}
fn next_text(rest: &mut &[u8]) -> Result<String, String> {
    String::from_utf8(next(rest)?.into()).map_err(|_| "not UTF-8".into())
}

/// 标题、其余部分的摘要，然后逐段写：线名、类型表，每个 `keep` 的名字、类型、结构、值。
fn encode(name: &str, snapshot: &Snapshot) -> Result<(String, Vec<u8>), String> {
    let mut body = vec![];
    part(&mut body, name.as_bytes());
    part(&mut body, snapshot.types.as_bytes());
    for (name, v) in &snapshot.values {
        let coder = v.coder.as_ref().map_err(|e| format!("keep {name}: {e}"))?;
        let data = coder
            .encode(v.addr)
            .map_err(|e| format!("keep {name}: {e}"))?;
        for bytes in [name.as_bytes(), v.ty.as_bytes(), v.shape.as_bytes(), &data] {
            part(&mut body, bytes);
        }
    }
    let digest = crate::sha256::hex(&body);
    Ok((digest.clone(), [TITLE, digest.as_bytes(), &body].concat()))
}

fn decode(
    name: &str,
    file: &[u8],
    live: &Arc<Meter>,
) -> Result<(String, Arc<Snapshot>), String> {
    let rest = file
        .strip_prefix(TITLE)
        .ok_or("this is not a saved `keep` file, or another host version wrote it")?;
    let (digest, body) = rest
        .split_at_checked(64)
        .ok_or("the content is not complete")?;
    if crate::sha256::hex(body).as_bytes() != digest {
        return Err("the content is damaged".into());
    }
    let mut rest = body;
    let owner = next_text(&mut rest)?;
    if owner != name {
        return Err(format!("this is the data of {owner}"));
    }
    let types = next_text(&mut rest)?;
    let (unit, errors) = x_xir::check(&types);
    if !errors.is_empty() {
        return Err("invalid type table".into());
    }
    let table = x_xir::TypeTable::new(unit.types);
    let mut values = BTreeMap::new();
    while !rest.is_empty() {
        let (name, ty) = (next_text(&mut rest)?, next_text(&mut rest)?);
        let (shape, data) = (next_text(&mut rest)?, next(&mut rest)?);
        let heap = Heap::new(live.copies());
        let coder = Coder::new(table.layouts(), &ty)?;
        let addr = coder
            .decode(data.into(), &heap)
            .map_err(|e| format!("keep {name}: {e}"))?;
        let value = Value {
            shape,
            ty,
            coder: Ok(Arc::new(coder)),
            addr,
            _owner: heap,
        };
        values.insert(name, value);
    }
    let types = types.into();
    let digest = String::from_utf8_lossy(digest).into_owned();
    Ok((digest, Arc::new(Snapshot { types, values })))
}

impl Store {
    fn open(rt: &Runtime, dir: &Path, require_existing: bool) -> Result<Self, String> {
        if require_existing {
            if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                return Err(format!(
                    "the directory of saved data is missing: {}",
                    dir.display()
                ));
            }
        } else {
            fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        Ok(Self {
            dir: dir.into(),
            require_existing,
            inner: Arc::downgrade(&rt.inner),
            wakeups: rt.wakeups.clone(),
            shelves: Default::default(),
            disk: Default::default(),
            saver: Default::default(),
            taken: Default::default(),
            stopping: Default::default(),
            _lock: lock(dir)?,
        })
    }
    /// 开头的摘要用来区分只有大小写不同的名字，也避开 Windows 保留的文件名。
    pub(in crate::runtime) fn dir(&self) -> &Path {
        &self.dir
    }
    fn file(&self, name: &str) -> PathBuf {
        let mark = &crate::sha256::hex(name.as_bytes())[..8];
        self.dir.join(format!("{mark}-{name}.keep"))
    }
    /// 上次存的数据，没有存过时为空。读不出来时说明原因，不能当成没有。
    pub(super) fn load(
        &self,
        name: &str,
        live: &Arc<Meter>,
    ) -> Result<Option<Arc<Snapshot>>, String> {
        let fresh = |s: &BTreeMap<String, Shelf>| s.get(name)?.fresh.clone();
        // 刚取出来还没写的更新。
        if let Some(fresh) = fresh(&self.shelves.lock().unwrap()) {
            return Ok(Some(fresh));
        }
        let _turn = self.disk.lock().unwrap();
        let path = self.file(name);
        let failed = |e: String| format!("cannot read the saved data {}: {e}", path.display());
        if self.require_existing && !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(failed("expected an existing `keep` file".into()));
        }
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound && !self.require_existing => return Ok(None),
            Err(e) => return Err(failed(e.to_string())),
        };
        let (digest, snapshot) = roomy(|| decode(name, &bytes, live)).map_err(failed)?;
        let mut shelves = self.shelves.lock().unwrap();
        shelves.entry(name.into()).or_default().digest = digest;
        Ok(Some(snapshot))
    }
    pub(super) fn put(&self, name: &str, snapshot: Arc<Snapshot>) {
        let mut shelves = self.shelves.lock().unwrap();
        shelves.entry(name.into()).or_default().fresh = Some(snapshot);
    }
    /// 工具调用刚成功，还拿着执行权时取一份：后面排队的调用可能很久。
    /// 连着很快的调用合起来取，免得复制数据占掉太多时间，剩下的由 [`Saver`] 去取。
    pub(in crate::runtime::v5) fn called(&self, vm: &Vm, queue: &Arc<CallQueue>) {
        let now = {
            let name = vm.st().name(vm.id);
            let shelves = self.shelves.lock().unwrap();
            let due = |s: &Shelf| Some(s.at?.elapsed() >= (s.cost * 10).min(PERIOD));
            shelves.get(&name).and_then(due).unwrap_or(true)
        };
        if now {
            self.take(vm, queue)
        }
    }
    /// 取一份。调用方正拿着这根线的执行权。
    fn take(&self, vm: &Vm, queue: &Arc<CallQueue>) {
        let name = {
            let st = vm.st();
            match st.strands.get(&vm.id) {
                Some(f) if f.lasting && f.faulted.is_none() => f.name.clone(),
                _ => return,
            }
        };
        let taken = (Arc::downgrade(queue), queue.turns() + 1);
        let start = Instant::now();
        let snapshot = export(vm);
        let failed = {
            let mut shelves = self.shelves.lock().unwrap();
            let shelf = shelves.entry(name.clone()).or_default();
            shelf.cost = start.elapsed();
            shelf.at = Some(Instant::now());
            match snapshot {
                Ok(snapshot) => {
                    shelf.taken = taken;
                    shelf.fresh = Some(snapshot);
                    return;
                }
                Err(e) => shelf.fail(e),
            }
        };
        self.report(vec![(name, failed)]);
    }
    /// 上次取过以后又执行过的线，排队去取。
    fn ask(self: &Arc<Self>) -> Vec<Asked> {
        let mut dirty = vec![];
        let Some(inner) = self.inner.upgrade() else {
            return dirty;
        };
        let st = Locked::new(&inner);
        for (&id, f) in &st.strands {
            let keeps = f.plan.native.as_ref().is_some_and(|m| m.has_keeps());
            if f.state != State::Active || !f.lasting || !keeps {
                continue;
            }
            let asked = Asked {
                name: f.name.clone(),
                queue: f.calls.clone(),
                turns: f.calls.turns(),
            };
            let mut shelves = self.shelves.lock().unwrap();
            let shelf = shelves.entry(f.name.clone()).or_default();
            if shelf.has(&asked) {
                continue;
            }
            if !std::mem::replace(&mut shelf.asked, true) {
                let (store, name, queue) = (self.clone(), f.name.clone(), f.calls.clone());
                drop(st.clock.spawn(async move {
                    if let Ok(_turn) = queue.ticket().await {
                        let vm = store.inner.upgrade().map(|inner| Vm::get(&inner, id));
                        if let Some(Ok(vm)) = vm {
                            store.take(&vm, &queue);
                        }
                    }
                    store.shelves.lock().unwrap().entry(name).or_default().asked = false;
                    store.taken.store(true, Ordering::Release);
                    if let Some(saver) = store.saver.get() {
                        saver.unpark();
                    }
                    store.wakeups.notify();
                }));
            }
            dirty.push(asked);
        }
        dirty
    }
    /// 取好了，或者这根线已经停下：停下时另外取过。
    fn done(&self, st: &Inner, asked: &Asked) -> bool {
        self.shelves.lock().unwrap()[&asked.name].has(asked)
            || !st
                .strands
                .values()
                .any(|f| f.native.is_some() && Arc::ptr_eq(&f.calls, &asked.queue))
    }
    /// 写完取出来的数据，返回没存成的线和原因。`all` 为假时，刚失败过的过一会儿再试。
    fn write(&self, all: bool) -> Vec<(String, String)> {
        let _turn = self.disk.lock().unwrap();
        let fresh: Vec<_> = {
            let shelves = self.shelves.lock().unwrap();
            let due = |s: &Shelf| all || !matches!(&s.failed, Some((t, _)) if t.elapsed() < RETRY);
            shelves
                .iter()
                .filter(|(_, s)| due(s))
                .filter_map(|(name, s)| Some((name.clone(), s.fresh.clone()?, s.digest.clone())))
                .collect()
        };
        // 先都写到旁边再一起改名：几根线一起改的数据，中途断电时尽量不分开。
        let ready: Vec<_> = fresh
            .into_iter()
            .map(|(name, snapshot, old)| {
                let written = roomy(|| encode(&name, &snapshot)).and_then(|(digest, data)| {
                    let changed = digest != old;
                    if changed {
                        write_new(&self.file(&name), &data).map_err(|e| self.failed(e))?;
                    }
                    Ok((digest, changed))
                });
                (name, snapshot, written)
            })
            .collect();
        let mut failures = vec![];
        let mut news = vec![];
        for (name, snapshot, written) in ready {
            let path = self.file(&name);
            let result = written.and_then(|(digest, changed)| {
                if changed {
                    crate::project::replace(&beside(&path), &path).map_err(|e| self.failed(e))?;
                }
                Ok(digest)
            });
            let mut shelves = self.shelves.lock().unwrap();
            let shelf = shelves.get_mut(&name).unwrap();
            match result {
                Ok(digest) => {
                    shelf.digest = digest;
                    shelf.failed = None;
                    // 写的时候可能又取了新的。
                    if matches!(&shelf.fresh, Some(f) if Arc::ptr_eq(f, &snapshot)) {
                        shelf.fresh = None;
                    }
                }
                Err(e) => {
                    news.push((name.clone(), shelf.fail(e.clone())));
                    failures.push((name, e));
                }
            }
        }
        // 改名也要落盘。Windows 没有这一步，文件系统自己保证。
        #[cfg(unix)]
        let _ = File::open(&self.dir).and_then(|dir| dir.sync_all());
        self.report(news);
        failures
    }
    /// 定时去取、去写，直到要停下。
    fn run(self: &Arc<Self>) {
        let _ = self.saver.set(std::thread::current());
        loop {
            std::thread::park_timeout(PERIOD);
            if self.stopping.load(Ordering::Acquire) {
                return;
            }
            if !self.taken.swap(false, Ordering::AcqRel) {
                self.ask();
            }
            self.write(false);
        }
    }
    /// 把存好的文件原样写一份到空目录里。
    fn copy(&self, to: &Path) -> std::io::Result<()> {
        let _turn = self.disk.lock().unwrap();
        fs::create_dir_all(to)?;
        if fs::read_dir(to)?.next().is_some() {
            return Err(std::io::Error::other("the directory is not empty"));
        }
        let mut made = vec![];
        let mut copy = || -> std::io::Result<()> {
            for file in fs::read_dir(&self.dir)? {
                let from = file?.path();
                if from.extension().is_some_and(|e| e == "keep") {
                    let data = fs::read(&from)?;
                    let path = to.join(from.file_name().unwrap());
                    made.push(path.clone());
                    let mut file = File::create_new(path)?;
                    file.write_all(&data)?;
                    file.sync_all()?;
                }
            }
            Ok(())
        };
        let done = copy();
        if done.is_err() {
            // 只有一半的不能留着让人用。
            for path in made {
                let _ = fs::remove_file(path);
            }
        }
        done
    }
    fn failed(&self, e: std::io::Error) -> String {
        format!("cannot write {}: {e}", self.dir.display())
    }
    fn report(&self, news: Vec<(String, Option<String>)>) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        for (name, reason) in news {
            if let Some(reason) = reason {
                Locked::new(&inner)
                    .events
                    .push(Event::Unsaved { name, reason });
                self.wakeups.notify();
            }
        }
    }
}

fn beside(path: &Path) -> PathBuf {
    path.with_extension("keep.new")
}
fn write_new(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut file = File::create(beside(path))?;
    file.write_all(data)?;
    file.sync_all()
}

struct Asked {
    name: String,
    queue: Arc<CallQueue>,
    turns: u64,
}
impl Shelf {
    /// 问的时候已经做完的，都取到了。
    fn has(&self, asked: &Asked) -> bool {
        let (queue, turns) = &self.taken;
        std::ptr::eq(queue.as_ptr(), &*asked.queue) && *turns >= asked.turns
    }
    /// 记下没存成的原因，和上次一样时不用再报告。
    fn fail(&mut self, reason: String) -> Option<String> {
        let known = matches!(&self.failed, Some((_, old)) if *old == reason);
        self.failed = Some((Instant::now(), reason.clone()));
        (!known).then_some(reason)
    }
}

/// 定时存盘的线程。丢掉时停下它，再把剩下的写完。
pub(in crate::runtime) struct Saver {
    store: Arc<Store>,
    thread: Option<JoinHandle<()>>,
}
impl Drop for Saver {
    fn drop(&mut self) {
        self.store.stopping.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
        self.store.write(true);
    }
}

impl Runtime {
    /// 把线的 `keep` 存进这个目录，下次启动时接着用。要在织入以前设置，一个目录只能给一个宿主用。
    pub fn save_to(&mut self, dir: &Path) -> Result<(), String> {
        self.bind_store(dir, false)
    }
    /// 严格恢复专用实例。目录必须存在，每根从磁盘恢复的线都必须有原存档。
    /// 织入后还要确认实例已激活。此模式不能检测合法旧副本的回滚。
    pub fn resume_from(&mut self, dir: &Path) -> Result<(), String> {
        self.bind_store(dir, true)
    }
    fn bind_store(&mut self, dir: &Path, require_existing: bool) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("data cannot be saved with a virtual clock".into());
        }
        if self.saver.is_some() || !self.st().strands.is_empty() {
            return Err(
                "the directory for saved data must be set before weaving, and only once".into(),
            );
        }
        let store = Arc::new(Store::open(self, dir, require_existing)?);
        self.st().store = Some(store.clone());
        let mine = store.clone();
        let thread = std::thread::Builder::new()
            .name("x-keep".into())
            .spawn(move || mine.run())
            .map_err(|e| format!("cannot start the thread that saves data: {e}"))?;
        self.saver = Some(Saver {
            store,
            thread: Some(thread),
        });
        Ok(())
    }
    /// 把现在的 `keep` 存好再返回。返回以后到下一次存盘以前，目录里的文件可以复制走。
    /// 线正在执行的，等它交出执行权，最多等 `timeout`。
    pub fn save(&self, timeout: Duration) -> Result<(), String> {
        let store = match &self.saver {
            Some(saver) => &saver.store,
            None => return Err("the host did not open a directory for saved data".into()),
        };
        let mut asked = store.ask();
        self.run_until(timeout, |rt| asked.iter().all(|a| store.done(&rt.st(), a)));
        let st = self.st();
        asked.retain(|a| !store.done(&st, a));
        drop(st);
        self.flush()?;
        match &asked[..] {
            [] => Ok(()),
            [a, ..] => Err(format!(
                "{} kept running, so its data was not saved within {timeout:?}",
                a.name
            )),
        }
    }
    /// 先存好，再写一份到另一个空目录里，那里可以给别的宿主用。
    /// 自己去复制的话，可能碰上正在存盘。
    pub fn save_copy(&self, to: &Path, timeout: Duration) -> Result<(), String> {
        self.save(timeout)?;
        let copied = self.saver.as_ref().map_or(Ok(()), |s| s.store.copy(to));
        copied.map_err(|e| format!("cannot write to {}: {e}", to.display()))
    }
    /// 把已经取出来的都写进文件，不等正在执行的线。全部拆出以后用它确认数据都存好了。
    pub fn flush(&self) -> Result<(), String> {
        let failures = self
            .saver
            .as_ref()
            .map_or_else(Vec::new, |s| s.store.write(true));
        if failures.is_empty() {
            return Ok(());
        }
        let line = |(name, e): (String, String)| format!("cannot save the data of {name}: {e}");
        Err(failures
            .into_iter()
            .map(line)
            .collect::<Vec<_>>()
            .join("; "))
    }
}
