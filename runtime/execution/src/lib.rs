//! 与镜像格式无关的 X 执行机制。这里只持有宿主资源，不直接执行镜像函数。
#![forbid(unsafe_code)]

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
