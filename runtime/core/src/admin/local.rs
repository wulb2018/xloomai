use super::*;

/// Only the embedding process is selectable. Never follows a PID.
pub struct SelfProcess;
impl Backend for SelfProcess {
    fn source(&self) -> Source {
        Source::Process
    }
    fn metrics(&self) -> io::Result<Metrics> {
        let n = crate::os::private_bytes() as u64;
        Ok(Metrics {
            status: Status::Running,
            memory: (n > 0).then_some(n),
            processes: Some(1),
            ..Default::default()
        })
    }
}
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
