//! Trusted asynchronous adapters. A generation is the identity of a Gate.
//! No user code, foreign stop or join runs under the runtime or gate lock.
use super::{Runtime, State, StrandId};
use std::{
    collections::{HashMap, VecDeque},
    ffi::c_void,
    marker::PhantomData,
    rc::Rc,
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex, Weak,
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum End {
    Stopped,
    Completed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum Reject {
    Closed = 1,
    Full = 2,
    Invalid = 3,
}

struct Queue {
    packets: VecDeque<Vec<u8>>,
    limit: usize,
    end: Option<End>,
    delivered: bool,
    revoked: bool,
    active: usize,
    stop: SyncSender<()>,
}

#[derive(Clone)]
pub struct Callback(Arc<Mutex<Queue>>);

impl Callback {
    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Fixed overflow policy: reject newest. Reserve before copying.
    pub fn post(&self, data: &[u8]) -> Result<(), Reject> {
        if data.len() > 4096 {
            return Err(Reject::Invalid);
        }
        {
            let mut q = self.lock();
            if q.end.is_some() {
                return Err(Reject::Closed);
            }
            if q.packets.len() + q.active >= q.limit {
                return Err(Reject::Full);
            }
            q.active += 1;
        }
        let packet = data.to_vec();
        let mut q = self.lock();
        q.active -= 1;
        if q.end.is_some() {
            return Err(Reject::Closed);
        }
        q.packets.push_back(packet);
        Ok(())
    }

    /// Nonblocking, including when requested by the producer itself.
    pub fn finish(&self, end: End) {
        let mut q = self.lock();
        if end == End::Stopped {
            q.revoked = true;
            q.packets.clear();
        }
        if q.end.is_none() {
            q.end = Some(end);
            let _ = q.stop.try_send(());
        }
    }
}

/// Thread-affine consumer. The adapter must listen for the stop request,
/// stop every producer, then join outside both the runtime and the callback.
pub struct Subscription {
    callback: Callback,
    stop: Receiver<()>,
    owner: PhantomData<Rc<()>>,
}

impl Subscription {
    pub fn producer(&self) -> Callback {
        self.callback.clone()
    }
    pub fn stop_requests(&self) -> &Receiver<()> {
        &self.stop
    }
    pub fn revoke(&self) {
        self.callback.finish(End::Stopped)
    }

    /// A revoked return is discarded. The operation itself may have run.
    pub fn consume<T>(&mut self, run: impl FnOnce(&[u8]) -> T) -> Result<Option<T>, Reject> {
        let packet = {
            let mut q = self.callback.lock();
            if q.revoked {
                return Err(Reject::Closed);
            }
            let Some(p) = q.packets.pop_front() else {
                return Ok(None);
            };
            p
        };
        let value = run(&packet);
        if self.callback.lock().revoked {
            return Err(Reject::Closed);
        }
        Ok(Some(value))
    }

    pub fn take_end(&mut self) -> Option<End> {
        let mut q = self.callback.lock();
        if q.delivered || q.active != 0 || !q.packets.is_empty() {
            return None;
        }
        let end = q.end?;
        q.delivered = true;
        Some(end)
    }

    /// Transfer a context and library pin to a foreign producer group.
    /// Dropping the ticket without join proof deliberately retains both.
    pub fn pin<L: 'static>(&self, library: L) -> Foreign<L> {
        Foreign {
            context: Box::into_raw(Box::new((self.producer(), library))),
        }
    }
}
impl Drop for Subscription {
    fn drop(&mut self) {
        self.revoke()
    }
}

pub struct Foreign<L> {
    context: *mut (Callback, L),
}
impl<L> Foreign<L> {
    pub fn context(&self) -> *mut c_void {
        // SAFETY: live until joined consumes this ticket. Share only the Callback.
        unsafe { std::ptr::addr_of_mut!((*self.context).0).cast() }
    }

    /// # Safety
    /// The owner must have joined all foreign threads using this context,
    /// including callers rejected at entry. A timeout is not proof.
    pub unsafe fn joined(self) {
        // SAFETY: unique ticket, all foreign accesses ended per caller.
        let pin = unsafe { Box::from_raw(self.context) };
        pin.0.finish(End::Stopped);
    }
}

/// # Safety
/// context comes from Foreign::context and is live throughout this call.
/// For nonzero len, data must be readable and immutable for len bytes.
pub unsafe extern "C" fn notify(context: *mut c_void, data: *const u8, len: usize) -> i32 {
    if context.is_null() || len > 4096 || (len > 0 && data.is_null()) {
        return Reject::Invalid as i32;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: producer contract above. Do not retain the borrowed data.
        let callback = unsafe { &*context.cast::<Callback>() };
        let packet = if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(data, len) }
        };
        callback.post(packet).err().map_or(0, |e| e as i32)
    })
    .unwrap_or(Reject::Invalid as i32)
}

#[derive(Default)]
pub(super) struct Registrations(
    HashMap<String, Weak<Mutex<Queue>>>,
    Vec<Weak<tokio::sync::Notify>>,
);
impl Registrations {
    pub(super) fn watch(&mut self, release: &Arc<tokio::sync::Notify>) {
        self.1.retain(|r| r.strong_count() > 0);
        self.1.push(Arc::downgrade(release));
    }
    pub(super) fn close(&mut self) {
        for release in self.1.drain(..).filter_map(|r| r.upgrade()) {
            release.notify_one();
        }
        for (_, weak) in self.0.drain() {
            if let Some(gate) = weak.upgrade() {
                Callback(gate).finish(End::Stopped)
            }
        }
    }
}
impl Drop for Registrations {
    fn drop(&mut self) {
        self.close()
    }
}

impl Runtime {
    /// Trusted host registration scoped to this exact active caller and key.
    pub fn subscribe_callback(
        &self,
        id: StrandId,
        key: &str,
        capacity: usize,
    ) -> Result<Subscription, Reject> {
        if !(1..=64).contains(&capacity) || key.is_empty() || key.len() > 128 {
            return Err(Reject::Invalid);
        }
        let mut inner = self.st();
        let strand = inner
            .strands
            .get_mut(&id)
            .filter(|f| f.state == State::Active && !f.retired && f.faulted.is_none())
            .ok_or(Reject::Closed)?;
        let entries = &mut strand.callbacks.0;
        entries.retain(|_, v| v.strong_count() > 0);
        if entries.len() >= 64 && !entries.contains_key(key) {
            return Err(Reject::Full);
        }
        let (tx, stop) = mpsc::sync_channel(1);
        let callback = Callback(Arc::new(Mutex::new(Queue {
            packets: VecDeque::new(),
            limit: capacity,
            end: None,
            delivered: false,
            revoked: false,
            active: 0,
            stop: tx,
        })));
        if let Some(old) = entries
            .insert(key.to_owned(), Arc::downgrade(&callback.0))
            .and_then(|w| w.upgrade())
        {
            Callback(old).finish(End::Stopped);
        }
        Ok(Subscription {
            callback,
            stop,
            owner: PhantomData,
        })
    }
}
