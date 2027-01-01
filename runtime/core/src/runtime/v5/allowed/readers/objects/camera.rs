use super::*;
use crate::devices::{Camera, Stream};
use endpoint::{closed, denied};
impl Runtime {
    pub fn allow_camera(
        &self,
        strand: &str,
        key: &str,
        policy: Camera,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() || !policy.bus.contains(&policy.device) {
            return Err("offline, or the camera changed".into());
        }
        self.install_allowed(strand, key, What::Camera(Arc::new(policy)), false, wait)
    }
}
pub(super) fn open(policy: Arc<Camera>, data: &[u8], stop: &dyn Fn() -> bool) -> ResultIo<Stream> {
    let mut args = Input::new(data);
    let mut req = section(&mut args)?;
    let mut dev = section(&mut req)?;
    if case(&mut dev)?.0 != policy.device.kind as usize
        || dev.bytes().ok_or_else(bad)? != policy.device.token
        || dev.i64() != Some(policy.device.generation)
    {
        return Err(denied());
    }
    let mut size = section(&mut req)?;
    if size.i64() != Some(policy.width as i64) || size.i64() != Some(policy.height as i64) {
        return Err(denied());
    }
    let depth = req.i64().filter(|d| (1..=8).contains(d)).ok_or_else(bad)? as usize;
    let budget = policy.budget.request(&mut req)?;
    if !budget.fits(policy.width, policy.height)
        || policy.stride > budget.bytes / depth / policy.height
    {
        return Err(io::Error::other(gui::PlatformError("budget_exceeded")));
    }
    Stream::start(policy, depth, stop)
}
pub(super) fn next(
    stream: &Stream,
    data: &[u8],
    stop: &dyn Fn() -> bool,
) -> ResultIo<(Vec<u8>, Option<u64>)> {
    let wait = Input::new(data)
        .i64()
        .filter(|ms| *ms >= 0)
        .ok_or_else(bad)?;
    let c = &stream.queue.camera;
    let frame = stream
        .queue
        .next(Duration::from_millis(wait as u64), stop, |n, bytes| {
            let mut out = Output(vec![0, 1]);
            out.record(|o| {
                o.record(|o| devices::fields(o, &c.device));
                o.i64(n as u64);
                o.record(|o| {
                    o.record(|o| {
                        o.i64(c.width as u64).i64(c.height as u64);
                    });
                    o.i64(c.stride as u64).bytes(bytes);
                });
            });
            out.0
        })?;
    if !stream.queue.live() {
        return Err(closed());
    }
    Ok(match frame {
        Some((seq, bytes)) => (bytes, Some(seq as u64)),
        None => (vec![0, 0], Some(0)),
    })
}
