//! Support compiled into trusted x86-64 artifacts. Never linked to xhost.
#![allow(
    dead_code,
    unused_variables,
    unused_mut,
    non_snake_case,
    dropping_references,
    dropping_copy_types
)]
use std::alloc::{alloc_zeroed, dealloc, Layout};
// The checked module may use any subset of synchronization operations.
#[allow(unused_imports)]
use std::sync::{
    atomic::{AtomicI64, Ordering::*},
    Arc, Mutex,
};
use std::thread::{Builder, JoinHandle};
type Answer = Result<i64, i32>;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Heap {
    ctx: *mut std::ffi::c_void,
    get: Option<unsafe extern "C" fn(*mut std::ffi::c_void, usize, usize) -> *mut u8>,
    put: Option<unsafe extern "C" fn(*mut std::ffi::c_void, *mut u8, usize, usize)>,
}
// The C provider must allow concurrent use until the enclosing call returns.
unsafe impl Send for Heap {}
struct Block {
    ptr: *mut u8,
    layout: Layout,
    heap: Option<Heap>,
}
impl Block {
    fn new(heap: Option<Heap>, bytes: usize, align: usize) -> Result<Self, i32> {
        let layout = Layout::from_size_align(bytes, align).map_err(|_| 2)?;
        let ptr = unsafe {
            match heap {
                Some(h) => (h.get.ok_or(1)?)(h.ctx, bytes, align),
                None => alloc_zeroed(layout),
            }
        };
        if ptr.is_null() {
            return Err(2);
        }
        let block = Self { ptr, layout, heap };
        if ptr as usize % align != 0 {
            return Err(2);
        }
        if heap.is_some() {
            unsafe { ptr.write_bytes(0, bytes) }
        }
        Ok(block)
    }
    fn words(&self) -> &[i64] {
        unsafe { std::slice::from_raw_parts(self.ptr.cast(), self.layout.size() / 8) }
    }
    fn words_mut(&mut self) -> &mut [i64] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr.cast(), self.layout.size() / 8) }
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        unsafe {
            match self.heap {
                Some(h) => {
                    (h.put.unwrap())(h.ctx, self.ptr, self.layout.size(), self.layout.align())
                }
                None => dealloc(self.ptr, self.layout),
            }
        }
    }
}

struct Task(Option<JoinHandle<Answer>>);
impl Task {
    fn start(work: impl FnOnce() -> Answer + Send + 'static) -> Result<Self, i32> {
        Builder::new()
            .spawn(work)
            .map(|handle| Self(Some(handle)))
            .map_err(|_| 3)
    }
    fn finish(mut self) -> Answer {
        self.0.take().unwrap().join().map_err(|_| 3)?
    }
}
impl Drop for Task {
    fn drop(&mut self) {
        // Early return already carries the first error. Never detach a worker.
        if let Some(handle) = self.0.take() {
            let _ = handle.join();
        }
    }
}

// Each slot owns an OS key only for this invocation. No destructor remains
// registered in the loading thread after a shared library call.
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn TlsAlloc() -> u32;
    fn TlsSetValue(key: u32, value: *mut u8) -> i32;
    fn TlsGetValue(key: u32) -> *mut u8;
    fn TlsFree(key: u32) -> i32;
}
#[cfg(target_os = "linux")]
extern "C" {
    fn pthread_key_create(key: *mut u32, destructor: Option<extern "C" fn(*mut u8)>) -> i32;
    fn pthread_setspecific(key: u32, value: *mut u8) -> i32;
    fn pthread_getspecific(key: u32) -> *mut u8;
    fn pthread_key_delete(key: u32) -> i32;
}
struct Slot(u32);
impl Slot {
    fn new(value: i64) -> Result<Self, i32> {
        #[cfg(windows)]
        let key = unsafe { TlsAlloc() };
        #[cfg(windows)]
        if key == u32::MAX {
            return Err(4);
        }
        #[cfg(target_os = "linux")]
        let mut key = 0;
        #[cfg(target_os = "linux")]
        if unsafe { pthread_key_create(&mut key, None) } != 0 {
            return Err(4);
        }
        let slot = Self(key);
        slot.store(value)?;
        Ok(slot)
    }
    fn store(&self, n: i64) -> Result<(), i32> {
        #[cfg(windows)]
        let ok = unsafe { TlsSetValue(self.0, n as *mut u8) } != 0;
        #[cfg(target_os = "linux")]
        let ok = unsafe { pthread_setspecific(self.0, n as *mut u8) } == 0;
        if ok {
            Ok(())
        } else {
            Err(4)
        }
    }
    fn load(&self) -> i64 {
        #[cfg(windows)]
        unsafe {
            TlsGetValue(self.0) as i64
        }
        #[cfg(target_os = "linux")]
        unsafe {
            pthread_getspecific(self.0) as i64
        }
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            TlsFree(self.0);
        }
        #[cfg(target_os = "linux")]
        unsafe {
            pthread_key_delete(self.0);
        }
    }
}
fn vector_add(a: [i64; 2], b: [i64; 2]) -> [i64; 2] {
    #[cfg(not(scalar))]
    if is_x86_feature_detected!("sse2") {
        use std::arch::x86_64::*;
        unsafe {
            let x = _mm_loadu_si128(a.as_ptr().cast());
            let y = _mm_loadu_si128(b.as_ptr().cast());
            let mut result = [0i64; 2];
            _mm_storeu_si128(result.as_mut_ptr().cast(), _mm_add_epi64(x, y));
            return result;
        }
    }
    [a[0].wrapping_add(b[0]), a[1].wrapping_add(b[1])]
}
