//! Graphics and compute. Device creation and native submission are host operations.
mod surface;
use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
pub use surface::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    D3d12,
    Vulkan,
    Software,
}
#[derive(Clone, Copy, Debug)]
pub struct Adapter {
    pub backend: Backend,
    pub upload_bytes: usize,
    pub max_pixels: usize,
    pub compute: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    Square,
    Installed(i64),
}
/// The embedder owns the native queue. Only signed, preinstalled assets
/// may be mapped by identifier. Drain or isolate outstanding work on error.
pub trait ComputeDriver: Send {
    fn adapter(&self) -> Adapter;
    fn allows(&self, _asset: i64) -> bool {
        false
    }
    fn dispatch(
        &mut self,
        kernel: Kernel,
        input: &[i32],
        wait: Duration,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Vec<i32>>;
}
struct Software;
impl ComputeDriver for Software {
    fn adapter(&self) -> Adapter {
        Adapter {
            backend: Backend::Software,
            upload_bytes: 262144,
            max_pixels: 0,
            compute: true,
        }
    }
    fn dispatch(
        &mut self,
        _: Kernel,
        input: &[i32],
        _: Duration,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Vec<i32>> {
        let mut out = Vec::with_capacity(input.len());
        for chunk in input.chunks(256) {
            if stop() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            out.extend(chunk.iter().map(|n| n * n));
        }
        Ok(out)
    }
}
/// A lost queue cannot be reused. Explicitly authorize a new queue to recover.
pub struct Compute {
    info: Option<Adapter>,
    driver: Mutex<Option<Box<dyn ComputeDriver>>>,
    pub(crate) live: Arc<AtomicBool>,
    pub(crate) owner: std::sync::OnceLock<crate::runtime::StrandId>,
}
impl Compute {
    pub fn software() -> Self {
        Self::new(Some(Box::new(Software))).expect("fixed software limits")
    }
    pub fn new(driver: Option<Box<dyn ComputeDriver>>) -> io::Result<Self> {
        let info = driver.as_ref().map(|d| d.adapter());
        if info.is_some_and(|i| {
            !(1..=67108864).contains(&i.upload_bytes) || i.max_pixels > i64::MAX as usize
        }) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            info,
            driver: Mutex::new(driver),
            live: Arc::new(AtomicBool::new(true)),
            owner: Default::default(),
        })
    }
    pub fn probe(&self) -> Option<Adapter> {
        self.info.filter(|_| self.live.load(Ordering::Acquire))
    }
    pub fn dispatch(
        &self,
        kernel: Kernel,
        values: &[i32],
        wait: Duration,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Vec<i32>> {
        let start = Instant::now();
        let info = self
            .probe()
            .filter(|i| i.compute)
            .ok_or(io::ErrorKind::Unsupported)?;
        if values.is_empty()
            || values.len() > 65536
            || values.len() > info.upload_bytes / 4
            || kernel == Kernel::Square && values.iter().any(|n| !(-46340..=46340).contains(n))
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut slot = self
            .driver
            .try_lock()
            .map_err(|_| io::ErrorKind::ResourceBusy)?;
        let driver = slot.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        if let Kernel::Installed(asset) = kernel {
            if asset <= 0 || !driver.allows(asset) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        if stop() || !self.live.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let left = wait
            .checked_sub(start.elapsed())
            .filter(|d| !d.is_zero())
            .ok_or(io::ErrorKind::TimedOut)?;
        let result = driver.dispatch(kernel, values, left, &|| {
            stop() || !self.live.load(Ordering::Acquire) || start.elapsed() >= wait
        });
        let checked = match result {
            Ok(_) if start.elapsed() >= wait => Err(io::ErrorKind::TimedOut.into()),
            Ok(_) if stop() => Err(io::ErrorKind::Interrupted.into()),
            Ok(ref out) if out.len() != values.len() => Err(io::ErrorKind::InvalidData.into()),
            other => other,
        };
        if checked.is_err() {
            self.live.store(false, Ordering::Release);
            *slot = None;
        }
        checked
    }
}
