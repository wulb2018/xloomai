//! A single host-filtered device inventory. No system paths or display names.
use std::io;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, OnceLock,
};
use tokio::sync::watch;
mod camera;
mod port;
mod printer;
pub(crate) use camera::Stream;
pub use camera::{Camera, CameraDriver, FrameSink};
pub(crate) use port::Lease;
pub use port::{Port, PortDriver, Ports};
pub use printer::{PrintState, Printer, Spooler};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Serial,
    Usb,
    Hid,
    Bluetooth,
    Camera,
    Printer,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Device {
    pub kind: Kind,
    pub token: Vec<u8>,
    pub generation: i64,
}

#[derive(Default, Clone, Copy)]
pub struct Power {
    pub external: Option<bool>,
    pub battery_milli: Option<u16>,
    pub saving: Option<bool>,
}

pub(crate) enum Notice {
    Attached(Device),
    Removed(Device),
    Sleeping,
    Resumed,
    Overflow,
}
pub(crate) struct State {
    pub sequence: i64,
    pub awake: bool,
    pub devices: Vec<Device>,
    pub notice: Notice,
    pub power: Power,
    pub valid: Arc<AtomicBool>,
}
impl State {
    fn publish(&mut self, notice: Notice) {
        self.valid.store(false, Ordering::Release);
        self.valid = Arc::new(AtomicBool::new(true));
        self.sequence += 1;
        self.notice = notice;
    }
}

/// One instance per authorization. A host must recheck the underlying device
/// before calling attach, including after resume or missed notifications.
pub struct Discovery {
    queues: camera::Queues,
    leases: port::Leases,
    pub(crate) updates: watch::Sender<State>,
    pub(crate) claimed: AtomicBool,
    pub(crate) owner: OnceLock<crate::runtime::StrandId>,
}
fn invalid() -> io::Error {
    io::ErrorKind::InvalidInput.into()
}
impl Discovery {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            queues: Default::default(),
            leases: Default::default(),
            updates: watch::Sender::new(State {
                sequence: 0,
                awake: true,
                devices: Vec::new(),
                notice: Notice::Overflow,
                power: Power::default(),
                valid: Arc::new(AtomicBool::new(true)),
            }),
            claimed: AtomicBool::new(false),
            owner: OnceLock::new(),
        })
    }
    fn update(&self, f: impl FnOnce(&mut State) -> Option<Notice>) -> io::Result<()> {
        self.updates
            .send_if_modified(|s| {
                if s.sequence == i64::MAX {
                    return false;
                }
                let Some(notice) = f(s) else {
                    return false;
                };
                s.publish(notice);
                true
            })
            .then_some(())
            .ok_or_else(invalid)?;
        // Never acquire a queue lock while holding the watch writer.
        self.queues
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|weak| {
                let Some(q) = weak.upgrade() else {
                    return false;
                };
                if q.live() {
                    return true;
                }
                q.stop();
                false
            });
        Ok(())
    }
    pub fn attach(&self, kind: Kind, token: Vec<u8>) -> io::Result<Device> {
        if !(1..=256).contains(&token.len()) {
            return Err(invalid());
        }
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes).map_err(|_| io::Error::other("device generation"))?;
        let d = Device {
            kind,
            token,
            generation: (i64::from_ne_bytes(bytes) & i64::MAX).max(1),
        };
        self.update(|s| {
            if !s.awake
                || s.devices.len() >= 256
                || s.devices.iter().any(|old| old.token == d.token)
            {
                return None;
            }
            s.devices.push(d.clone());
            Some(Notice::Attached(d.clone()))
        })?;
        Ok(d)
    }
    pub fn remove(&self, d: &Device) -> io::Result<()> {
        self.update(|s| {
            let pos = s.devices.iter().position(|old| old == d)?;
            Some(Notice::Removed(s.devices.remove(pos)))
        })
    }
    pub fn set_awake(&self, awake: bool) -> io::Result<()> {
        self.update(|s| {
            if s.awake == awake {
                return None;
            }
            s.awake = awake;
            s.devices.clear();
            Some(if awake {
                Notice::Resumed
            } else {
                Notice::Sleeping
            })
        })
    }
    pub fn overflow(&self) -> io::Result<()> {
        self.update(|s| {
            s.devices.clear();
            Some(Notice::Overflow)
        })
    }
    pub fn set_power(&self, power: Power) -> io::Result<()> {
        if power.battery_milli.is_some_and(|n| n > 1000) {
            return Err(invalid());
        }
        self.updates.send_modify(|s| s.power = power);
        Ok(())
    }
    pub fn contains(&self, device: &Device) -> bool {
        self.updates.borrow().devices.contains(device)
    }
}
