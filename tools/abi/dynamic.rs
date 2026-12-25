//! Standalone host for the two exact prototypes in reference.h.
use std::ffi::{c_int, c_long, c_void, CStr};
use std::mem::{align_of, offset_of, size_of, transmute};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut, NonNull};

#[cfg(windows)]
mod loader {
    use super::*;
    use std::os::windows::ffi::OsStrExt;

    pub const FILE: &str = "abi168.dll";
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
        fn GetLastError() -> u32;
    }
    pub fn open(path: &Path) -> Result<NonNull<c_void>, u32> {
        let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // Absolute path, dependencies restricted to System32.
        unsafe {
            NonNull::new(LoadLibraryExW(name.as_ptr(), null_mut(), 0x800))
                .ok_or_else(|| GetLastError())
        }
    }
    pub unsafe fn lookup(handle: NonNull<c_void>, name: &CStr) -> Result<NonNull<c_void>, u32> {
        NonNull::new(GetProcAddress(handle.as_ptr(), name.as_ptr().cast()))
            .ok_or_else(|| GetLastError())
    }
    pub unsafe fn close(handle: NonNull<c_void>) -> bool {
        FreeLibrary(handle.as_ptr()) != 0
    }
}

#[cfg(target_os = "linux")]
mod loader {
    use super::*;
    use std::ffi::{c_char, CString};
    use std::os::unix::ffi::OsStrExt;

    pub const FILE: &str = "libabi168.so";
    #[link(name = "dl")]
    extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(module: *mut c_void, name: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
        fn dlclose(module: *mut c_void) -> c_int;
    }
    // 1 denotes a loader diagnostic, not errno. Discard text containing paths.
    unsafe fn result(ptr: *mut c_void) -> Result<NonNull<c_void>, u32> {
        if !dlerror().is_null() {
            return Err(1);
        }
        NonNull::new(ptr).ok_or(0)
    }
    pub fn open(path: &Path) -> Result<NonNull<c_void>, u32> {
        let name = CString::new(path.as_os_str().as_bytes()).unwrap();
        unsafe {
            dlerror();
            result(dlopen(name.as_ptr(), 2)) // RTLD_NOW | RTLD_LOCAL
        }
    }
    pub unsafe fn lookup(handle: NonNull<c_void>, name: &CStr) -> Result<NonNull<c_void>, u32> {
        dlerror();
        result(dlsym(handle.as_ptr(), name.as_ptr()))
    }
    pub unsafe fn close(handle: NonNull<c_void>) -> bool {
        dlclose(handle.as_ptr()) == 0
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Inner {
    tag: u8,
    delta: c_long,
    code: u16,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Record {
    id: i32,
    inner: Inner,
    scale: f64,
    flags: u8,
}

type Callback = unsafe extern "C" fn(*mut c_void, u8) -> u32;
type Transform = unsafe extern "C" fn(Record) -> Record;
type Visit =
    unsafe extern "C" fn(*const u8, usize, Option<Callback>, *mut c_void, *mut u32) -> c_int;

#[derive(Debug, PartialEq, Clone, Copy)]
struct Context {
    state: u32,
    calls: usize,
    seen: [u8; 6],
}
impl Context {
    fn new(state: u32) -> Self {
        Self {
            state,
            calls: 0,
            seen: [0; 6],
        }
    }
    fn ptr(&mut self) -> *mut c_void {
        std::ptr::from_mut(self).cast()
    }
}

// No allocation, unchecked indexing, checked arithmetic or unwinding in the callback.
// The only caller is abi_visit, synchronously borrowing our live, exclusive Context.
unsafe extern "C" fn collect(context: *mut c_void, byte: u8) -> u32 {
    let ctx = &mut *context.cast::<Context>();
    if let Some(slot) = ctx.seen.get_mut(ctx.calls) {
        *slot = byte;
    }
    ctx.calls = ctx.calls.wrapping_add(1);
    ctx.state = ctx.state.wrapping_mul(31).wrapping_add(byte.into());
    ctx.state
}

struct Library(Option<NonNull<c_void>>);
impl Library {
    fn release(&mut self) -> bool {
        let Some(handle) = self.0.take() else {
            return false;
        };
        // Only the owner closes. No symbol escapes exercise().
        unsafe { loader::close(handle) }
    }

    fn exercise(&self) {
        let handle = self.0.unwrap();
        // SAFETY: fixed names, same target and C object as the reference executable.
        // The missing symbol is only queried, never cast to a callable type.
        let (transform, visit) = unsafe {
            let missing = loader::lookup(handle, c"abi168_absent").unwrap_err();
            println!("missing_symbol {missing}");
            let t = loader::lookup(handle, c"abi_transform").expect("transform");
            let v = loader::lookup(handle, c"abi_visit").expect("visit");
            (
                transmute::<*mut c_void, Transform>(t.as_ptr()),
                transmute::<*mut c_void, Visit>(v.as_ptr()),
            )
        };
        let input = Record {
            id: -17,
            inner: Inner {
                tag: 3,
                delta: -1234567,
                code: 0x1234,
            },
            scale: 1.25,
            flags: 0x81,
        };
        // Compare named fields only. The second delta exercises the high bits of LP64.
        let ret = unsafe { transform(input) };
        println!(
            "returned [{},{},{},{},{},{}]",
            ret.id, ret.inner.tag, ret.inner.delta, ret.inner.code, ret.scale, ret.flags
        );
        let mut edge = input;
        edge.inner.delta = c_long::MIN + 9;
        let edge_ret = unsafe { transform(edge) };
        println!("long_delta {}", edge_ret.inner.delta);

        let bytes = [0x41, 0, 0xff, 0x80, 0x42];
        let other = [3, 0xff, 1];
        let mut a = Context::new(7);
        let mut b = Context::new(u32::MAX);
        let mut out = 99;
        // SAFETY: each slice and output lives across the whole call. Only the
        // documented NULL cases below omit a pointer. C retains nothing.
        unsafe {
            let status = visit(
                bytes.as_ptr(),
                bytes.len(),
                Some(collect),
                a.ptr(),
                &mut out,
            );
            println!("visit [{status},{out},{},{}]", a.calls, a.state);
            let saved_a = a;
            let mut sum_b = 99;
            let second = visit(
                other.as_ptr(),
                other.len(),
                Some(collect),
                b.ptr(),
                &mut sum_b,
            );
            assert_eq!(a, saved_a);
            let saved_b = b;
            let mut resumed = 99;
            let third = visit(other.as_ptr(), 1, Some(collect), a.ptr(), &mut resumed);
            assert_eq!(b, saved_b);
            println!("second [{second},{sum_b},{},{}]", b.calls, b.state);
            println!("resumed [{third},{resumed},{},{}]", a.calls, a.state);
            println!("order_a {:?}", a.seen);
            println!("order_b {:?}", b.seen);
            let saved = a;
            let mut empty = 99;
            let zero = visit(null(), 0, Some(collect), a.ptr(), &mut empty);
            println!("empty [{zero},{empty}]");
            let mut invalid = 99;
            let bad = visit(null(), 1, Some(collect), a.ptr(), &mut invalid);
            println!("invalid [{bad},{invalid}]");
            let mut sentinel = 99;
            let no_cb = visit(bytes.as_ptr(), bytes.len(), None, a.ptr(), &mut sentinel);
            println!("null_callback [{no_cb},{sentinel}]");
            let no_out = visit(
                bytes.as_ptr(),
                bytes.len(),
                Some(collect),
                a.ptr(),
                null_mut(),
            );
            println!("null_output {no_out}");
            assert_eq!(a, saved);
            println!("boundary_calls {}", a.calls - saved.calls);
        }
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        if self.0.is_some() {
            let _ = self.release();
        }
    }
}

fn main() {
    assert_eq!(std::env::args_os().len(), 1);
    let root = PathBuf::from(env!("ABI168_BUILD")).canonicalize().unwrap();
    let exe = std::env::current_exe().unwrap().canonicalize().unwrap();
    assert!(root.is_absolute() && exe.parent() == Some(root.as_path()));
    let path = root.join(loader::FILE);
    assert!(path.symlink_metadata().unwrap().is_file());
    assert_eq!(path.canonicalize().unwrap(), path);
    let missing = root.join("absent").join(loader::FILE);
    assert!(!root.join("absent").try_exists().unwrap());
    match loader::open(&missing) {
        Err(code) => println!("missing_file {code}"),
        Ok(handle) => {
            drop(Library(Some(handle)));
            panic!("unexpected load");
        }
    }
    let inner = [
        size_of::<Inner>(),
        align_of::<Inner>(),
        offset_of!(Inner, tag),
        offset_of!(Inner, delta),
        offset_of!(Inner, code),
    ];
    let record = [
        size_of::<Record>(),
        align_of::<Record>(),
        offset_of!(Record, id),
        offset_of!(Record, inner),
        offset_of!(Record, scale),
        offset_of!(Record, flags),
    ];
    let layout = [&[c_long::BITS as usize][..], &inner, &record].concat();
    assert_eq!(format!("{layout:?}"), env!("ABI168_LAYOUT"), "C layout");
    println!("long_bits {}", c_long::BITS);
    println!("inner {inner:?}");
    println!("record {record:?}");
    for round in 1..=2 {
        let mut lib = Library(Some(loader::open(&path).expect("open")));
        println!("opened {round}");
        lib.exercise();
        assert!(lib.release(), "close");
        println!("released {round}");
    }
}
