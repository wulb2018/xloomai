use super::*;
use crate::devices::{Kind as DeviceKind, Lease, Port, Ports};
use endpoint::{closed, denied};

pub(in crate::runtime::v5::allowed::readers) struct Connection {
    driver: Box<dyn Port>,
    _lease: Lease,
    policy: Arc<Ports>,
    writable: bool,
    capacity: usize,
    pending: Option<Vec<u8>>,
}
fn number(i: &mut Input<'_>) -> ResultIo<i64> {
    i.i64().ok_or_else(bad)
}
fn timeout(i: &mut Input<'_>) -> ResultIo<Duration> {
    Ok(Duration::from_millis(
        number(i)?.try_into().map_err(|_| bad())?,
    ))
}
impl Connection {
    pub(super) fn open(policy: Arc<Ports>, data: &[u8], stop: &dyn Fn() -> bool) -> ResultIo<Self> {
        let mut args = Input::new(data);
        let mut i = section(&mut args)?;
        let mut dev = section(&mut i)?;
        let kind = policy.device.kind as usize;
        if case(&mut dev)?.0 != kind
            || dev.bytes().ok_or_else(bad)? != policy.device.token
            || number(&mut dev)? != policy.device.generation
        {
            return Err(denied());
        }
        let (tag, mut channel) = case(&mut i)?;
        if tag != kind || number(&mut channel)? != policy.endpoint {
            return Err(denied());
        }
        let writable = byte(&mut i)? != 0;
        let exclusive = byte(&mut i)? != 0;
        let capacity = usize::try_from(number(&mut i)?).map_err(|_| bad())?;
        if capacity == 0
            || capacity > policy.capacity
            || (writable && !policy.writable)
            || (policy.device.kind == DeviceKind::Serial && !exclusive)
        {
            return Err(denied());
        }
        let lease = policy.reserve(exclusive)?;
        let cancelled = || stop() || !policy.bus.contains(&policy.device);
        if cancelled() {
            return Err(closed());
        }
        let driver = policy.driver.open(writable, exclusive, &cancelled)?;
        if cancelled() {
            return Err(closed());
        }
        Ok(Self {
            driver,
            _lease: lease,
            policy,
            writable,
            capacity,
            pending: None,
        })
    }
    pub(in crate::runtime::v5::allowed::readers) fn live(&self) -> bool {
        self.policy.bus.contains(&self.policy.device)
    }
    pub(in crate::runtime::v5::allowed::readers) fn accept(&mut self, step: u64) -> bool {
        if step == 2 {
            return true;
        }
        if !self.live() {
            return false;
        }
        if step == 1 {
            self.pending = None;
        }
        true
    }
    pub(super) fn operate(
        &mut self,
        member: usize,
        data: &[u8],
        stop: &dyn Fn() -> bool,
    ) -> ResultIo<(Vec<u8>, Option<u64>)> {
        let mut i = Input::new(data);
        let mut out = Output(vec![0]);
        let policy = &self.policy;
        let detached = || !policy.bus.contains(&policy.device);
        let cancelled = || stop() || detached();
        if stop() {
            return Err(closed());
        }
        if member == 1 {
            let wait = timeout(&mut i)?;
            if !detached() && self.pending.is_none() {
                let mut buffer = vec![0; self.capacity];
                let read = self.driver.read(&mut buffer, wait, &cancelled);
                if !detached() {
                    if let Some(n) = read? {
                        if n > buffer.len() {
                            return Err(bad());
                        }
                        buffer.truncate(n);
                        self.pending = Some(buffer);
                    }
                }
            }
            if detached() {
                self.pending = None;
                system::choice(&mut out, 2);
                return Ok((out.0, Some(2)));
            }
            if let Some(bytes) = &self.pending {
                out.u32(0).record(|o| {
                    o.bytes(bytes);
                });
                return Ok((out.0, Some(1)));
            }
            system::choice(&mut out, 1);
        } else {
            if !self.writable {
                return Err(denied());
            }
            let n = i.count().ok_or_else(bad)?;
            if n > self.capacity {
                return Err(bad());
            }
            let bytes = i.take(n).ok_or_else(bad)?;
            let wait = timeout(&mut i)?;
            if cancelled() {
                return Err(closed());
            }
            let count = self.driver.write(bytes, wait, &cancelled)?;
            if count > n {
                return Err(io::ErrorKind::InvalidData.into());
            }
            out.i64(count as u64);
        }
        Ok((out.0, Some(0)))
    }
}
impl Runtime {
    pub fn allow_ports(
        &self,
        strand: &str,
        key: &str,
        policy: Ports,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() || !policy.bus.contains(&policy.device) {
            return Err("offline, or the device changed".into());
        }
        self.install_allowed(strand, key, What::Ports(Arc::new(policy)), false, wait)
    }
}
