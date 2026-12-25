//! Private C adapter, built as a cdylib outside the workspace.
#[cfg(not(panic = "abort"))]
compile_error!("FFI probe requires panic=abort");

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use x_agent::{Response, Tools};
use x_runtime::{Runtime, StrandId};

const NULL: i32 = 1;
const HANDLE: i32 = 2;
const TOOL: i32 = 3;
const SIGNATURE: i32 = 4;
const RUNTIME: i32 = 5;
const CLEANUP: i32 = 6;
const SOURCE: i32 = 7;

struct Instance {
    rt: Runtime,
    id: StrandId,
}

impl Instance {
    fn open(source: u32) -> Result<Self, i32> {
        let (file, bytes): (&str, &[u8]) = match source {
            0 => (env!("X180_GOOD"), include_bytes!(env!("X180_GOOD"))),
            1 => (env!("X180_BAD"), include_bytes!(env!("X180_BAD"))),
            _ => return Err(SOURCE),
        };
        // The parent owns the fresh build tree. No path is taken from C.
        let path = Path::new(file);
        if !path.is_absolute()
            || !path.symlink_metadata().is_ok_and(|m| m.is_file())
            || std::fs::read(path).map_err(|_| SOURCE)? != bytes
        {
            return Err(SOURCE);
        }
        let rt = Runtime::new().map_err(|_| RUNTIME)?;
        let id = rt.weave(path).map_err(|_| RUNTIME)?;
        Ok(Self { rt, id })
    }

    fn bind(&self) -> Result<Tools<'_>, i32> {
        let tools = Tools::bind(&self.rt, self.id).map_err(|_| RUNTIME)?;
        let img = self.rt.image_info(self.id).ok_or(RUNTIME)?;
        if img.strand != "state.Ledger"
            || img.version != 1
            || img.abi_version != 6
            || !img.previews.is_empty()
            || !self.rt.ports(self.id).is_empty()
            || !img.nets.is_empty()
            || !img.keys.is_empty()
            || !img.listens.is_empty()
            || !img.sources.is_empty()
            || self.rt.resource_snapshot() != Default::default()
        {
            return Err(RUNTIME);
        }
        // Tools::bind checks the description against the image. This second
        // check compares the actual image contracts against ledger.h.
        if img.tools.len() != 2
            || img.tools.get("change").map(String::as_str) != Some("(delta: I64) -> I64")
            || img.tools.get("current").map(String::as_str) != Some("() -> I64")
        {
            return Err(SIGNATURE);
        }
        Ok(tools)
    }

    fn call(&self, op: u32, delta: i64, calls: &mut u64) -> Result<i64, i32> {
        let (name, args) = match op {
            1 => ("change", format!(r#"{{"delta":{delta}}}"#)),
            2 => ("current", "{}".into()),
            _ => return Err(TOOL),
        };
        let tools = self.bind()?;
        // Count entry into Tools, including any attempt that fails in the runtime.
        *calls += 1;
        let response = tools
            .call_within(name, &args, None, Some(Duration::from_secs(3)))
            .map_err(|_| RUNTIME)?;
        match response {
            Response::Value(value) => value.as_i64().ok_or(RUNTIME),
            Response::Draft(_) => Err(RUNTIME),
        }
    }

    fn close(self) -> Result<(), i32> {
        self.rt.unweave(self.id);
        let clean = self.rt.state(self.id).is_none()
            && self.rt.strand_count() == 0
            && self.rt.live_region_bytes() == 0
            && !self.rt.has_pending()
            && self.rt.resource_snapshot() == Default::default();
        let shadow = self.rt.shadow_dir().to_owned();
        drop(self);
        if !clean || shadow.try_exists().map_err(|_| CLEANUP)? {
            return Err(CLEANUP);
        }
        Ok(())
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Counts {
    live: u64,
    woven: u64,
    rejected: u64,
    calls: u64,
    cleaned: u64,
}

#[derive(Default)]
struct Registry {
    handles: BTreeMap<u64, Instance>,
    counts: Counts,
}

static NEXT: Mutex<u64> = Mutex::new(1);
thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
}

impl Registry {
    fn retire(&mut self, instance: Instance) -> Result<(), i32> {
        instance.close()?;
        self.counts.cleaned += 1;
        Ok(())
    }

    fn create(&mut self, source: u32) -> Result<u64, i32> {
        // Even a failed creation consumes its number. Never wrap to an old handle.
        let handle = {
            let mut next = NEXT.lock().map_err(|_| RUNTIME)?;
            let value = *next;
            *next = value.checked_add(1).ok_or(HANDLE)?;
            value
        };
        let instance = Instance::open(source)?;
        self.counts.woven += 1;
        let checked = instance.bind().map(|_| ());
        if let Err(err) = checked {
            self.counts.rejected += 1;
            self.retire(instance)?;
            return Err(err);
        }
        self.handles.insert(handle, instance);
        Ok(handle)
    }
}

// SAFETY: ledger.h requires a valid, aligned, exclusively writable output.
// Check NULL before doing work. There is a single write, only on success.
unsafe fn output<T>(out: *mut T, f: impl FnOnce(&mut Registry) -> Result<T, i32>) -> i32 {
    if out.is_null() {
        return NULL;
    }
    match REGISTRY.with_borrow_mut(f) {
        Ok(value) => {
            out.write(value);
            0
        }
        Err(status) => status,
    }
}

#[no_mangle]
pub unsafe extern "C" fn ledger_create(source: u32, out: *mut u64) -> i32 {
    output(out, |r| r.create(source))
}
#[no_mangle]
pub unsafe extern "C" fn ledger_call(handle: u64, op: u32, delta: i64, out: *mut i64) -> i32 {
    output(out, |r| {
        r.handles
            .get(&handle)
            .ok_or(HANDLE)?
            .call(op, delta, &mut r.counts.calls)
    })
}
#[no_mangle]
pub extern "C" fn ledger_release(handle: u64) -> i32 {
    REGISTRY.with_borrow_mut(|r| {
        let Some(instance) = r.handles.remove(&handle) else {
            return HANDLE;
        };
        r.retire(instance).err().unwrap_or(0)
    })
}
#[no_mangle]
pub unsafe extern "C" fn ledger_snapshot(out: *mut Counts) -> i32 {
    output(out, |r| {
        Ok(Counts {
            live: r.handles.len() as u64,
            ..r.counts
        })
    })
}
