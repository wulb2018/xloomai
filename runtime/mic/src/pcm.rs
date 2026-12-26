//! Host-provisioned PCM devices. Device selection is explicit. Probing a
//! catalog does not open a microphone or speaker.
use std::{
    io,
    sync::atomic::{AtomicI64, Ordering},
    sync::{Arc, Mutex},
};
#[cfg(target_os = "linux")]
mod alsa;
#[cfg(target_os = "linux")]
pub use alsa::Alsa;
#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::WinMm;

/// Both operations must be bounded and nonblocking. Capture returns None
/// while no data is available, and NotConnected after device removal.
pub trait Stream: Send {
    fn capture(&mut self) -> io::Result<Option<Vec<i16>>> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
    fn play(&mut self, _: &[i16]) -> io::Result<usize> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}
pub trait Device: Send + Sync {
    fn open(&self, recording: bool, rate: u32) -> io::Result<Box<dyn Stream>>;
}
#[derive(Clone)]
pub struct Port {
    pub id: Vec<u8>,
    pub label: String,
    pub default: bool,
    pub input: bool,
    pub output: bool,
    pub device: Arc<dyn Device>,
}
#[derive(Clone, PartialEq, Eq)]
pub struct Info {
    pub id: Vec<u8>,
    pub label: String,
    pub epoch: i64,
    pub default: bool,
    pub input: bool,
    pub output: bool,
}
impl Port {
    fn info(&self, epoch: i64) -> Info {
        Info {
            id: self.id.clone(),
            label: self.label.clone(),
            default: self.default,
            input: self.input,
            output: self.output,
            epoch,
        }
    }
}
static EPOCH: AtomicI64 = AtomicI64::new(1);
/// The host publishes a fresh catalog after hardware or selection changes.
/// Even identical labels cannot make an old snapshot valid again.
#[derive(Default)]
pub struct Catalog(Mutex<(i64, Vec<Port>)>);
impl Catalog {
    pub fn replace(&self, ports: Vec<Port>) -> io::Result<()> {
        let mut keys = std::collections::BTreeSet::new();
        if ports.len() > 256
            || ports.iter().any(|p| {
                p.id.is_empty()
                    || p.id.len() > 256
                    || p.label.len() > 1024
                    || !keys.insert(&p.id)
                    || !(p.input || p.output)
            })
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut state = self.0.lock().unwrap();
        let epoch = EPOCH.fetch_add(1, Ordering::Relaxed);
        if epoch <= 0 {
            return Err(io::ErrorKind::QuotaExceeded.into());
        }
        *state = (epoch, ports);
        Ok(())
    }
    pub fn devices(&self) -> Vec<Info> {
        let (epoch, ports) = &*self.0.lock().unwrap();
        ports.iter().map(|p| p.info(*epoch)).collect()
    }
    pub fn current(&self, epoch: i64) -> bool {
        self.0.lock().unwrap().0 == epoch
    }
    pub fn open(&self, info: &Info, recording: bool, rate: u32) -> io::Result<Box<dyn Stream>> {
        if !(8000..=192000).contains(&rate) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let device = {
            let (epoch, ports) = &*self.0.lock().unwrap();
            ports
                .iter()
                .find(|p| p.info(*epoch) == *info && if recording { p.input } else { p.output })
                .ok_or(io::ErrorKind::NotConnected)?
                .device
                .clone()
        };
        let stream = device.open(recording, rate)?;
        if !self.current(info.epoch) {
            return Err(io::ErrorKind::NotConnected.into());
        }
        Ok(stream)
    }
}
