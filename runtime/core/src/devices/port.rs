use super::*;
use std::{sync::Mutex, time::Duration};

/// A single native endpoint. The adapter must enforce native identity,
/// exclusive access across processes, and observe both deadline and stop.
pub trait PortDriver: Send + Sync {
    fn open(
        &self,
        writable: bool,
        exclusive: bool,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Box<dyn Port>>;
}
pub trait Port: Send {
    /// None means timeout. Some(0) is an empty message.
    fn read(
        &mut self,
        buffer: &mut [u8],
        wait: Duration,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Option<usize>>;
    /// A short write is final. Never replay the unwritten tail.
    fn write(&mut self, data: &[u8], wait: Duration, stop: &dyn Fn() -> bool) -> io::Result<usize>;
}

pub struct Ports {
    pub(crate) bus: Arc<Discovery>,
    pub(crate) device: Device,
    pub(crate) endpoint: i64,
    pub(crate) writable: bool,
    pub(crate) capacity: usize,
    pub(crate) driver: Arc<dyn PortDriver>,
    pub(crate) owner: OnceLock<crate::runtime::StrandId>,
}
impl Ports {
    pub fn new(
        bus: Arc<Discovery>,
        device: Device,
        endpoint: i64,
        writable: bool,
        capacity: usize,
        driver: Arc<dyn PortDriver>,
    ) -> io::Result<Self> {
        let valid = match device.kind {
            Kind::Serial => (1..=4_000_000).contains(&endpoint),
            Kind::Usb => (1..=255).contains(&endpoint),
            Kind::Hid => (0..=255).contains(&endpoint),
            Kind::Bluetooth => endpoint > 0,
            _ => false,
        };
        if !valid || !(1..=1_048_576).contains(&capacity) || !bus.contains(&device) {
            return Err(invalid());
        }
        Ok(Self {
            bus,
            device,
            endpoint,
            writable,
            capacity,
            driver,
            owner: OnceLock::new(),
        })
    }
    pub(crate) fn reserve(&self, exclusive: bool) -> io::Result<Lease> {
        let mut list = self.bus.leases.lock().map_err(|_| invalid())?;
        if !self.bus.contains(&self.device) {
            return Err(io::ErrorKind::NotConnected.into());
        }
        if list
            .iter()
            .any(|(t, x)| t == &self.device.token && (*x || exclusive))
        {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        list.push((self.device.token.clone(), exclusive));
        Ok(Lease(self.bus.clone(), self.device.token.clone()))
    }
}
pub(super) type Leases = Mutex<Vec<(Vec<u8>, bool)>>;
pub(crate) struct Lease(Arc<Discovery>, Vec<u8>);
impl Drop for Lease {
    fn drop(&mut self) {
        let mut list = self.0.leases.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = list.iter().position(|(t, _)| t == &self.1) {
            list.swap_remove(i);
        }
    }
}
