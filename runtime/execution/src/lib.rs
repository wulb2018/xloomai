//! 与镜像格式无关的 X 执行机制。这里只持有宿主资源，不直接执行镜像函数。
#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicUsize, Ordering};

static STACK: AtomicUsize = AtomicUsize::new(16 << 20);

/// 执行线代码的线程的栈，默认 16 MiB。第一次运行线以前设置，以后再设只影响新线程。
pub fn set_stack(bytes: usize) {
    STACK.store(bytes, Ordering::Relaxed);
}

pub fn stack() -> usize {
    STACK.load(Ordering::Relaxed)
}

/// 会执行线代码的线程都从这里开。
pub fn thread(name: impl Into<String>) -> std::thread::Builder {
    std::thread::Builder::new().name(name.into()).stack_size(stack())
}

mod queue;
pub mod scheduler;
pub use queue::Activation;
pub use queue::{CallQueue, OwnedTurn, QueueError, Turn};
mod effects;
pub use effects::{Branch, Deferred, Effects, GroupError};
mod budget;
pub use budget::{Budget, OverBudget};
mod field;
pub use field::{Access, Field, FieldStorage, Watchers};
mod generations;
pub use generations::{Generations, Reader};
mod owner;
pub use owner::{Owner, ReadGuard, ValueId};
