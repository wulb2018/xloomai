use std::sync::{Condvar, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueError {
    Unavailable,
    Poisoned,
}

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Loading,
    Open,
    Poisoned,
    Closed,
}

#[derive(Default)]
struct State {
    phase: Phase,
    issued: u64,
    serving: u64,
    running: bool,
}

/// 每次激活使用独立队列。旧队列关闭后不可重开，旧调用不会进入下一代。
#[derive(Default)]
pub struct CallQueue {
    state: Mutex<State>,
    changed: Condvar,
}

/// 覆盖整个调用，包括调用内部的等待。执行用户代码时不持有队列锁。
#[must_use]
pub struct Turn<'a>(&'a CallQueue);

impl CallQueue {
    pub fn publish(&self) {
        let mut s = self.state.lock().unwrap();
        if s.phase == Phase::Loading {
            s.phase = Phase::Open;
        }
    }

    pub fn is_open(&self) -> bool {
        self.state.lock().unwrap().phase == Phase::Open
    }

    pub fn enter(&self) -> Result<Turn<'_>, QueueError> {
        let mut s = self.state.lock().unwrap();
        // 尚未发布时不可取号，否则第一个正常请求会永远等一个空号。
        if s.phase == Phase::Loading {
            return Err(QueueError::Unavailable);
        }
        let ticket = s.issued;
        s.issued = ticket.wrapping_add(1);
        loop {
            match s.phase {
                Phase::Loading | Phase::Closed => return Err(QueueError::Unavailable),
                Phase::Poisoned => return Err(QueueError::Poisoned),
                Phase::Open if ticket == s.serving => {
                    s.running = true;
                    return Ok(Turn(self));
                }
                Phase::Open => s = self.changed.wait(s).unwrap(),
            }
        }
    }

    /// 先拒绝所有排队及后续请求，再由拆出方在编排状态锁外等待当前调用。
    pub fn close(&self) {
        self.state.lock().unwrap().phase = Phase::Closed;
        self.changed.notify_all();
    }

    pub fn wait_idle(&self) {
        let s = self.state.lock().unwrap();
        drop(self.changed.wait_while(s, |s| s.running).unwrap());
    }
}

impl Turn<'_> {
    pub fn poison(&self) {
        let mut s = self.0.state.lock().unwrap();
        if s.phase == Phase::Open {
            s.phase = Phase::Poisoned;
            self.0.changed.notify_all();
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut s = self.0.state.lock().unwrap();
        s.running = false;
        s.serving = s.serving.wrapping_add(1);
        self.0.changed.notify_all();
    }
}
