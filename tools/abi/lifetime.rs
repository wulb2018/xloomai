//! 174: native producers, fixed entry points, one logical subscription key.
//! Build as a disposable process. A failed invariant must not unwind and free
//! resources while C might still be executing.
#[cfg(not(panic = "abort"))]
compile_error!("build with -Cpanic=abort");

use std::ffi::{c_int, c_void, CStr};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Barrier, Mutex};
use std::thread::{self, ThreadId};

type Ptr = *mut c_void;
type Notify = unsafe extern "C" fn(Ptr, *const u8, usize) -> c_int;
type Start = unsafe extern "C" fn(Notify, Ptr) -> Ptr;
type Post = unsafe extern "C" fn(Ptr, u8) -> c_int;
type Take = unsafe extern "C" fn(Ptr) -> c_int;
type Join = unsafe extern "C" fn(Ptr) -> c_int;

#[cfg(windows)]
mod loader {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    pub const NAME: &str = "abi174.dll";
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: Ptr, flags: u32) -> Ptr;
        fn GetProcAddress(handle: Ptr, name: *const u8) -> Ptr;
        fn FreeLibrary(handle: Ptr) -> i32;
    }
    pub unsafe fn open(path: &Path) -> Ptr {
        let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), 0x800)
    }
    pub unsafe fn symbol(handle: Ptr, name: &CStr) -> Ptr {
        GetProcAddress(handle, name.as_ptr().cast())
    }
    pub unsafe fn close(handle: Ptr) -> bool {
        FreeLibrary(handle) != 0
    }
}

#[cfg(target_os = "linux")]
mod loader {
    use super::*;
    use std::ffi::{c_char, CString};
    use std::os::unix::ffi::OsStrExt;
    pub const NAME: &str = "libabi174.so";
    #[link(name = "dl")]
    extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> Ptr;
        fn dlsym(handle: Ptr, name: *const c_char) -> Ptr;
        fn dlclose(handle: Ptr) -> c_int;
    }
    pub unsafe fn open(path: &Path) -> Ptr {
        let name = CString::new(path.as_os_str().as_bytes()).unwrap();
        dlopen(name.as_ptr(), 2)
    }
    pub unsafe fn symbol(handle: Ptr, name: &CStr) -> Ptr {
        dlsym(handle, name.as_ptr())
    }
    pub unsafe fn close(handle: Ptr) -> bool {
        dlclose(handle) == 0
    }
}

struct Api {
    start: Start,
    post: Post,
    take: Take,
    join: Join,
}

impl Api {
    unsafe fn bind(handle: Ptr) -> Self {
        let find = |name: &CStr| {
            let raw = loader::symbol(handle, name);
            assert!(!raw.is_null());
            raw
        };
        // Names and signatures are fixed by producer.c, never supplied by a caller.
        Self {
            start: std::mem::transmute::<Ptr, Start>(find(c"abi_start")),
            post: std::mem::transmute::<Ptr, Post>(find(c"abi_post")),
            take: std::mem::transmute::<Ptr, Take>(find(c"abi_take")),
            join: std::mem::transmute::<Ptr, Join>(find(c"abi_join")),
        }
    }
}

#[derive(Default)]
struct Counts {
    received: usize,
    rejected: usize,
    in_flight: usize,
    requested: bool,
    producer_stop: bool,
    joined: bool,
    packets: Vec<[u8; 4]>,
}

#[derive(Default)]
struct Slot {
    current: Option<usize>,
    generations: [Counts; 2],
}

impl Slot {
    // Admission and revocation use the same lock. A stale stop cannot clear the new binding.
    fn stop(&mut self, generation: usize) -> bool {
        self.generations[generation].requested = true;
        if self.current == Some(generation) {
            self.current = None;
            true
        } else {
            false
        }
    }

    fn drained(&self, generation: usize) -> bool {
        let g = &self.generations[generation];
        g.requested && self.current != Some(generation) && g.joined && g.in_flight == 0
    }

    fn record(&self, event: &str, generation: usize) {
        let g = &self.generations[generation];
        println!(
            "{event} {} {} {} {} {} {} {} {} {}",
            generation + 1,
            self.current.map_or(0, |n| n + 1),
            g.requested,
            g.received,
            g.rejected,
            g.in_flight,
            g.producer_stop,
            g.joined,
            self.drained(generation)
        );
    }
}

struct Context {
    owner: ThreadId,
    generation: usize,
    slot: Arc<Mutex<Slot>>,
    entered: Barrier,
    resume: Barrier,
}

// SAFETY: C borrows the stable allocation until join. Packets are stack-backed
// and copied during this call. All accesses to the shared slot are synchronized.
unsafe extern "C" fn notify(raw: Ptr, data: *const u8, len: usize) -> c_int {
    let ctx = &*raw.cast::<Context>();
    assert_ne!(thread::current().id(), ctx.owner);
    assert_eq!(len, 4);
    let packet = *data.cast::<[u8; 4]>();
    let id = ctx.generation;
    {
        let mut slot = ctx.slot.lock().unwrap();
        if slot.current != Some(id) {
            slot.generations[id].rejected += 1;
            return 0;
        }
        let g = &mut slot.generations[id];
        g.received += 1;
        g.in_flight += 1;
    }
    if packet[0] == 2 {
        // Test-only rendezvous with the owner. No mutex held, no self-join.
        ctx.entered.wait();
        ctx.resume.wait();
    }
    let mut slot = ctx.slot.lock().unwrap();
    if packet[0] == 6 {
        assert!(slot.stop(id));
        slot.record("self_stop", id);
    }
    let g = &mut slot.generations[id];
    g.packets.push(packet);
    g.in_flight -= 1;
    1
}

struct Worker<'a> {
    api: &'a Api,
    raw: Ptr,
    context: Arc<Context>,
    pending: bool,
}

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        // A live producer may still hold the context. Never free it on an early exit.
        if !self.raw.is_null() {
            std::process::abort();
        }
    }
}

impl<'a> Worker<'a> {
    fn start(api: &'a Api, slot: &Arc<Mutex<Slot>>, generation: usize) -> Self {
        let context = Arc::new(Context {
            owner: thread::current().id(),
            generation,
            slot: slot.clone(),
            entered: Barrier::new(2),
            resume: Barrier::new(2),
        });
        let ptr = Arc::as_ptr(&context).cast_mut().cast();
        let raw = unsafe { (api.start)(notify, ptr) };
        assert!(!raw.is_null());
        let mut table = slot.lock().unwrap();
        assert!(table.current.is_none());
        assert!(table.generations.iter().all(|g| g.in_flight == 0));
        table.current = Some(generation);
        table.record("registered", generation);
        Self {
            api,
            raw,
            context,
            pending: false,
        }
    }
    fn post(&mut self, marker: u8) {
        assert!(!self.pending && marker != 0);
        assert_eq!(unsafe { (self.api.post)(self.raw, marker) }, 1);
        self.pending = true;
    }
    fn returned(&mut self, expected: c_int, event: &str) {
        assert!(self.pending);
        assert_eq!(unsafe { (self.api.take)(self.raw) }, expected);
        self.pending = false;
        let slot = self.context.slot.lock().unwrap();
        let id = self.context.generation;
        assert_eq!(slot.generations[id].in_flight, 0);
        assert!(!slot.drained(id));
        slot.record(event, id);
    }
    fn finish(mut self) -> Arc<Context> {
        let id = self.context.generation;
        assert_eq!(thread::current().id(), self.context.owner);
        assert!(!self.pending);
        assert_eq!(unsafe { (self.api.post)(self.raw, 0) }, 1);
        {
            let mut slot = self.context.slot.lock().unwrap();
            slot.generations[id].producer_stop = true;
            assert!(!slot.drained(id));
            slot.record("producer_stop", id);
        }
        assert_eq!(unsafe { (self.api.join)(self.raw) }, 1);
        self.raw = std::ptr::null_mut();
        let mut slot = self.context.slot.lock().unwrap();
        slot.generations[id].joined = true;
        assert!(slot.drained(id));
        slot.record("joined", id);
        drop(slot);
        self.context.clone()
    }
}

fn exercise(api: &Api, stall: bool) {
    let slot = Arc::new(Mutex::new(Slot::default()));
    let mut old = Worker::start(api, &slot, 0);
    old.post(1);
    old.returned(1, "normal");
    old.post(2);
    old.context.entered.wait();
    {
        let mut state = slot.lock().unwrap();
        state.record("entered", 0);
        assert!(state.stop(0));
        assert_eq!(state.generations[0].in_flight, 1);
        assert!(!state.drained(0));
        state.record("stopped", 0);
        assert!(!state.stop(0));
        state.record("repeat_stop", 0);
    }
    if stall {
        // Negative run: the parent must terminate this entire process.
        std::io::stdout().flush().unwrap();
        thread::park_timeout(std::time::Duration::from_secs(30));
        std::process::abort();
    }
    old.context.resume.wait();
    old.returned(1, "old_returned");
    old.post(3);
    old.returned(0, "late_before_rebind");

    let mut new = Worker::start(api, &slot, 1);
    old.post(4);
    old.returned(0, "late_after_rebind");
    {
        let mut state = slot.lock().unwrap();
        assert!(!state.stop(0));
        assert_eq!(state.current, Some(1));
        state.record("stale_stop", 0);
    }
    new.post(5);
    new.returned(1, "new_delivery");
    new.post(6);
    new.returned(1, "self_returned");
    new.post(7);
    new.returned(0, "late_after_self_stop");

    let contexts = (old.finish(), new.finish());
    drop(contexts);
    // The only remaining reference to the table is the controller's.
    assert_eq!(Arc::strong_count(&slot), 1);
    let table = slot.lock().unwrap();
    for (id, g) in table.generations.iter().enumerate() {
        assert!(table.drained(id));
        println!("packets{} {:?}", id + 1, g.packets);
    }
    println!("contexts_released");
}

fn main() {
    assert_eq!(std::env::args_os().len(), 1);
    let root = Path::new(env!("ABI174_BUILD")).canonicalize().unwrap();
    let exe = std::env::current_exe().unwrap().canonicalize().unwrap();
    assert!(root.is_absolute() && exe.parent() == Some(&root));
    let path = root.join(loader::NAME);
    assert!(path.symlink_metadata().unwrap().is_file());
    assert_eq!(path.canonicalize().unwrap(), path);
    let handle = unsafe { loader::open(&path) };
    assert!(!handle.is_null());
    {
        let api = unsafe { Api::bind(handle) };
        exercise(&api, std::env::var_os("ABI174_STALL").is_some());
    }
    // No worker or borrowed symbol lives past exercise().
    assert!(unsafe { loader::close(handle) });
    println!("library_released");
}
