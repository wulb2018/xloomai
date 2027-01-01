//! 运行时用到的两把锁。
//!
//! - [`Locked`]：内部状态锁。宿主回调和编排代码都要拿它，但绝不能在持有它时调用线代码
//!   （线会回调宿主、再次取锁）。为了让这种错误立刻暴露，同一线程重入时直接 panic，而不是死锁。
//! - [`OrchLock`]：可重入的编排锁。编排操作（插入、退役、替换、推进）互相串行，
//!   同一线程里的嵌套调用（例如替换内部会推进生命周期）可以重入。

use std::cell::Cell;
use std::ops::{Deref, DerefMut};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread::{self, ThreadId};

thread_local! {
    static HOLDING: Cell<usize> = const { Cell::new(0) };
}

pub struct Locked<'a, T> {
    guard: MutexGuard<'a, T>,
    key: usize,
}

impl<'a, T> Locked<'a, T> {
    pub fn new(m: &'a Mutex<T>) -> Self {
        let key = m as *const Mutex<T> as usize;
        HOLDING.with(|h| {
            if h.get() == key {
                panic!("the runtime state lock was taken twice by the same thread (was strand code called while holding it?)");
            }
        });
        let guard = m.lock().unwrap_or_else(|e| e.into_inner());
        let prev = HOLDING.with(|h| h.replace(key));
        debug_assert_eq!(prev, 0);
        Locked { guard, key }
    }
}

impl<T> Drop for Locked<'_, T> {
    fn drop(&mut self) {
        HOLDING.with(|h| {
            if h.get() == self.key {
                h.set(0);
            }
        });
    }
}

impl<T> Deref for Locked<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> DerefMut for Locked<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

#[derive(Default)]
pub struct OrchLock {
    state: Mutex<(Option<ThreadId>, usize)>,
    cv: Condvar,
}

pub struct OrchGuard<'a> {
    lock: &'a OrchLock,
}

impl OrchLock {
    /// 当前线程是否已经持有编排锁。
    pub fn held(&self) -> bool {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.0 == Some(thread::current().id())
    }

    pub fn lock(&self) -> OrchGuard<'_> {
        let me = thread::current().id();
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match st.0 {
                None => {
                    *st = (Some(me), 1);
                    break;
                }
                Some(t) if t == me => {
                    st.1 += 1;
                    break;
                }
                Some(_) => st = self.cv.wait(st).unwrap_or_else(|e| e.into_inner()),
            }
        }
        OrchGuard { lock: self }
    }
}

impl Drop for OrchGuard<'_> {
    fn drop(&mut self) {
        let mut st = self.lock.state.lock().unwrap_or_else(|e| e.into_inner());
        st.1 -= 1;
        if st.1 == 0 {
            st.0 = None;
            self.lock.cv.notify_one();
        }
    }
}
