//! A bounded one-shot capture protocol for a trusted input provider.
//! Packets never contain paths, credentials or model-specific information.
use std::{
    io::{self, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError},
    thread,
    time::{Duration, Instant},
};
pub use x_mic::pcm;

pub const BEGIN: u8 = 1;
pub const FINISH: u8 = 2;
const READY: u16 = u16::MAX;
const RATE: usize = 16000;
const BLOCK: usize = 2048;
const MAX_SECONDS: u64 = 300;
const STALL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Unavailable,
    Denied,
    Changed,
    Interrupted,
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::PermissionDenied => Self::Denied,
            io::ErrorKind::NotConnected => Self::Changed,
            _ => Self::Interrupted,
        }
    }
}

/// Run a single, already approved input. A disconnected command channel
/// aborts. Only an explicit finish can produce the zero-length end marker.
pub fn serve(
    port: pcm::Port,
    current: impl Fn() -> bool,
    finish: Receiver<()>,
    output: &mut impl Write,
) -> Result<(), Failure> {
    let catalog = pcm::Catalog::default();
    catalog.replace(vec![port])?;
    let device = catalog.devices().pop().ok_or(Failure::Unavailable)?;
    if !current() || !device.input {
        return Err(Failure::Changed);
    }
    let mut stream = catalog.open(&device, true, RATE as u32)?;
    if !current() {
        return Err(Failure::Changed);
    }
    output.write_all(&READY.to_le_bytes())?;
    output.flush()?;
    let start = Instant::now();
    let mut received = start;
    let mut checked = start;
    loop {
        match finish.try_recv() {
            Ok(()) => break,
            Err(TryRecvError::Disconnected) => return Err(Failure::Interrupted),
            Err(TryRecvError::Empty) => {}
        }
        if received.elapsed() >= STALL || start.elapsed() >= Duration::from_secs(MAX_SECONDS + 2) {
            return Err(Failure::Interrupted);
        }
        if checked.elapsed() >= Duration::from_millis(80) {
            if !current() {
                return Err(Failure::Changed);
            }
            checked = Instant::now();
        }
        let Some(samples) = stream.capture()? else {
            match finish.recv_timeout(Duration::from_millis(2)) {
                Ok(()) => break,
                Err(RecvTimeoutError::Disconnected) => return Err(Failure::Interrupted),
                Err(RecvTimeoutError::Timeout) => continue,
            }
        };
        if samples.is_empty() || received.elapsed() >= STALL {
            return Err(Failure::Interrupted);
        }
        if !current() {
            return Err(Failure::Changed);
        }
        received = Instant::now();
        checked = received;
        for chunk in samples.chunks(BLOCK) {
            let mut data = [0u8; 2 + BLOCK * 2];
            data[..2].copy_from_slice(&(chunk.len() as u16).to_le_bytes());
            for (dst, sample) in data[2..].chunks_exact_mut(2).zip(chunk) {
                dst.copy_from_slice(&sample.to_le_bytes());
            }
            output.write_all(&data[..2 + chunk.len() * 2])?;
            output.flush()?;
        }
    }
    drop(stream);
    if !current() {
        return Err(Failure::Changed);
    }
    if received.elapsed() >= STALL {
        return Err(Failure::Interrupted);
    }
    output.write_all(&0u16.to_le_bytes())?;
    output.flush()?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Open,
    Denied,
    Changed,
    Interrupted,
    Invalid,
    Timeout,
    Cancelled,
}

pub struct Clip {
    samples: Vec<i16>,
    pub capped: bool,
}
impl Clip {
    /// Synthesize mono PCM without opening an input device.
    pub fn silence(millis: u64) -> Result<Self, String> {
        if !(1..=MAX_SECONDS * 1_000).contains(&millis) {
            return Err(x_ide_text::t!("静音时长无效。").into());
        }
        Ok(Self {
            samples: vec![0; (millis * RATE as u64 / 1_000) as usize],
            capped: false,
        })
    }
    pub fn samples(&self) -> &[i16] {
        &self.samples
    }
    pub fn peak(&self) -> u16 {
        self.samples
            .iter()
            .map(|v| v.unsigned_abs())
            .max()
            .unwrap_or(0)
    }
    /// Apply a fixed integer gain in place, consuming the clip on error.
    /// A caller cannot observe partially scaled samples or a wrapped value.
    pub fn amplified(mut self, gain: u8) -> Result<Self, String> {
        if !(1..=8).contains(&gain) {
            return Err(x_ide_text::t!("录音增益超出范围。").into());
        }
        if gain != 1 {
            for sample in &mut self.samples {
                *sample = sample
                    .checked_mul(i16::from(gain))
                    .ok_or(x_ide_text::t!("录音增益会导致削波。"))?;
            }
        }
        Ok(self)
    }
    pub fn wav(&self) -> Result<Vec<u8>, String> {
        x_mic::dictation_wav(&self.samples)
    }
}

enum Packet {
    Ready,
    Samples(Vec<i16>),
    End,
    Invalid,
    Eof,
}

fn read_packet(source: &mut impl Read) -> io::Result<Packet> {
    let mut len = [0; 2];
    source.read_exact(&mut len)?;
    let count = u16::from_le_bytes(len);
    if count == READY {
        return Ok(Packet::Ready);
    }
    if count == 0 {
        let mut extra = [0];
        return Ok(if source.read(&mut extra)? == 0 {
            Packet::End
        } else {
            Packet::Invalid
        });
    }
    if count as usize > BLOCK {
        return Ok(Packet::Invalid);
    }
    let mut bytes = [0; BLOCK * 2];
    let data = &mut bytes[..count as usize * 2];
    source.read_exact(data)?;
    Ok(Packet::Samples(
        data.chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]]))
            .collect(),
    ))
}

struct Worker(Child);
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn volume(samples: &[i16]) -> f64 {
    let energy: f64 = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
    let rms = (energy / samples.len() as f64).sqrt() / 32768.0;
    ((20.0 * rms.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Capture from an installed, trusted worker. The host supplies a lifetime
/// guard before the first byte, keeping the worker tied to the host. Drop
/// the only finish sender to cancel. Report only fresh levels to the caller.
pub fn record<G>(
    worker: &Path,
    seconds: u64,
    finish: &Receiver<()>,
    guard: impl FnOnce(&Child) -> io::Result<G>,
    mut level: impl FnMut(u64, f64),
) -> Result<Clip, Error> {
    if !worker.is_absolute() || !(1..=MAX_SECONDS).contains(&seconds) {
        return Err(Error::Invalid);
    }
    if !matches!(finish.try_recv(), Err(TryRecvError::Empty)) {
        return Err(Error::Cancelled);
    }
    let mut cmd = Command::new(worker);
    cmd.arg("--pcm16")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .current_dir(worker.parent().ok_or(Error::Open)?)
        .env_clear();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
        for key in ["SystemRoot", "windir"] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
    }
    let mut child = Worker(cmd.spawn().map_err(|_| Error::Open)?);
    let _guard = guard(&child.0).map_err(|_| Error::Open)?;
    let mut input = child.0.stdin.take().ok_or(Error::Open)?;
    let mut output = child.0.stdout.take().ok_or(Error::Open)?;
    let (tx, rx) = mpsc::sync_channel(4);
    let reader = thread::Builder::new()
        .spawn(move || loop {
            let packet = read_packet(&mut output).unwrap_or(Packet::Eof);
            let done = matches!(packet, Packet::Invalid | Packet::End | Packet::Eof);
            if tx.send(packet).is_err() || done {
                break;
            }
        })
        .map_err(|_| Error::Open)?;
    let mut samples = Vec::new();
    let max = seconds as usize * RATE;
    let mut capped = false;
    let mut ready = None::<Instant>;
    let mut closing = false;
    let mut deadline = Instant::now() + Duration::from_secs(8);
    let result = (|| {
        input.write_all(&[BEGIN]).map_err(|_| Error::Open)?;
        loop {
            let manual = match finish.try_recv() {
                Ok(()) => true,
                Err(TryRecvError::Disconnected) => return Err(Error::Cancelled),
                Err(TryRecvError::Empty) => false,
            };
            let now = Instant::now();
            if now >= deadline {
                return Err(Error::Timeout);
            }
            if !closing {
                capped = ready
                    .is_some_and(|t| now.duration_since(t) >= Duration::from_secs(seconds))
                    || samples.len() >= max;
                if manual || capped {
                    input.write_all(&[FINISH]).map_err(|_| Error::Interrupted)?;
                    closing = true;
                    deadline = now + STALL;
                }
            }
            let packet = match rx.recv_timeout(Duration::from_millis(10)) {
                Ok(packet) => packet,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Interrupted),
            };
            match packet {
                Packet::Ready if ready.is_none() => {
                    ready = Some(Instant::now());
                    if !closing {
                        deadline = Instant::now() + STALL;
                    }
                }
                Packet::Samples(data) => {
                    let start = ready.ok_or(Error::Invalid)?;
                    let n = data.len().min(max - samples.len());
                    samples.extend_from_slice(&data[..n]);
                    if !closing {
                        deadline = Instant::now() + STALL;
                        level(start.elapsed().as_millis() as u64, volume(&data));
                    }
                }
                Packet::End | Packet::Eof => {
                    let until = deadline.min(Instant::now() + STALL);
                    let status = loop {
                        if let Some(status) = child.0.try_wait().map_err(|_| Error::Interrupted)? {
                            break status;
                        }
                        if Instant::now() >= until {
                            return Err(Error::Timeout);
                        }
                        if matches!(finish.try_recv(), Err(TryRecvError::Disconnected)) {
                            return Err(Error::Cancelled);
                        }
                        thread::sleep(Duration::from_millis(5));
                    };
                    if !status.success() {
                        return Err(match status.code() {
                            Some(2) => Error::Changed,
                            Some(3) => Error::Denied,
                            Some(4) => Error::Open,
                            _ => Error::Interrupted,
                        });
                    }
                    if !closing || ready.is_none() || !matches!(packet, Packet::End) {
                        return Err(Error::Interrupted);
                    }
                    return Ok(Clip {
                        capped: capped || samples.len() == max,
                        samples,
                    });
                }
                _ => return Err(Error::Invalid),
            }
        }
    })();
    drop(rx);
    drop(input);
    drop(_guard);
    drop(child);
    let _ = reader.join();
    result
}
