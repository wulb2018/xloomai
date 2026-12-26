use super::*;
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex, Weak},
    time::{Duration, Instant},
};

/// Bind a native source to a single verified camera and fixed RGBA layout.
/// The returned guard must stop and drain callbacks on drop.
pub trait CameraDriver: Send + Sync {
    fn start(&self, sink: FrameSink, stop: &dyn Fn() -> bool) -> io::Result<Box<dyn Send>>;
}
pub struct Camera {
    pub(crate) bus: Arc<Discovery>,
    pub(crate) device: Device,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) stride: usize,
    pub(crate) budget: crate::MediaBudget,
    pub(crate) driver: Arc<dyn CameraDriver>,
    pub(crate) owner: OnceLock<crate::runtime::StrandId>,
}
impl Camera {
    pub fn new(
        bus: Arc<Discovery>,
        device: Device,
        width: usize,
        height: usize,
        stride: usize,
        budget: crate::MediaBudget,
        driver: Arc<dyn CameraDriver>,
    ) -> io::Result<Self> {
        if device.kind != Kind::Camera
            || !bus.contains(&device)
            || !budget.fits(width, height)
            || stride < width * 4
            || stride > budget.bytes / height
        {
            return Err(invalid());
        }
        Ok(Self {
            bus,
            device,
            width,
            height,
            stride,
            budget,
            driver,
            owner: OnceLock::new(),
        })
    }
}
#[derive(Default)]
struct Frames {
    through: i64,
    stopped: bool,
    frames: VecDeque<(i64, Vec<u8>)>,
}
pub(crate) struct Queue {
    pub camera: Arc<Camera>,
    depth: usize,
    state: Mutex<Frames>,
    wake: Condvar,
}
/// Weak handle, so a late callback cannot keep the stream alive.
#[derive(Clone)]
pub struct FrameSink(Weak<Queue>);
impl FrameSink {
    /// Return the assigned sequence. Padding is always zeroed.
    pub fn push(&self, rgba: &[u8]) -> io::Result<i64> {
        let q = self.0.upgrade().ok_or(io::ErrorKind::NotConnected)?;
        let c = &q.camera;
        if rgba.len() != c.stride * c.height {
            return Err(invalid());
        }
        let mut s = q.state.lock().map_err(|_| invalid())?;
        if s.stopped || !q.live() {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let seq = s.through.checked_add(1).ok_or_else(invalid)?;
        if s.frames.len() == q.depth {
            s.frames.pop_front();
        }
        let mut bytes = rgba.to_vec();
        for row in bytes.chunks_exact_mut(c.stride) {
            row[c.width * 4..].fill(0);
        }
        s.frames.push_back((seq, bytes));
        s.through = seq;
        q.wake.notify_all();
        Ok(seq)
    }
    pub fn stopped(&self) -> bool {
        self.0
            .upgrade()
            .is_none_or(|q| !q.live() || q.state.lock().map_or(true, |s| s.stopped))
    }
}
impl Queue {
    pub(crate) fn live(&self) -> bool {
        self.camera.bus.contains(&self.camera.device)
    }
    pub(crate) fn stop(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.stopped = true;
        state.frames.clear();
        self.wake.notify_all();
    }
    pub(crate) fn next<T>(
        &self,
        wait: Duration,
        stop: &dyn Fn() -> bool,
        encode: impl FnOnce(i64, &[u8]) -> T,
    ) -> io::Result<Option<(i64, T)>> {
        let start = Instant::now();
        let mut state = self.state.lock().map_err(|_| invalid())?;
        loop {
            if state.stopped || !self.live() || stop() {
                return Err(io::ErrorKind::NotConnected.into());
            }
            if let Some((n, data)) = state.frames.front() {
                return Ok(Some((*n, encode(*n, data))));
            }
            let left = wait.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Ok(None);
            }
            state = self
                .wake
                .wait_timeout(state, left.min(Duration::from_millis(10)))
                .map_err(|_| invalid())?
                .0;
        }
    }
    pub(crate) fn accept(&self, seq: u64) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if state.stopped || !self.live() {
            return false;
        }
        if state.frames.front().is_some_and(|(n, _)| *n as u64 == seq) {
            state.frames.pop_front();
        }
        true
    }
}
pub(crate) struct Stream {
    pub queue: Arc<Queue>,
    _guard: Box<dyn Send>,
}
impl Stream {
    pub(crate) fn start(
        camera: Arc<Camera>,
        depth: usize,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Self> {
        let queue = Arc::new(Queue {
            camera,
            depth,
            state: Mutex::default(),
            wake: Condvar::new(),
        });
        let weak = Arc::downgrade(&queue);
        {
            let mut queues = queue.camera.bus.queues.lock().map_err(|_| invalid())?;
            queues.retain(|w| w.strong_count() > 0);
            if !queue.live() || stop() {
                return Err(io::ErrorKind::NotConnected.into());
            }
            queues.push(weak.clone());
        }
        let guard = queue
            .camera
            .driver
            .start(FrameSink(weak), &|| stop() || !queue.live())?;
        let stream = Self {
            queue,
            _guard: guard,
        };
        if stop() || !stream.queue.live() {
            return Err(io::ErrorKind::NotConnected.into());
        }
        Ok(stream)
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.queue.stop();
    }
}
pub(super) type Queues = Mutex<Vec<Weak<Queue>>>;
