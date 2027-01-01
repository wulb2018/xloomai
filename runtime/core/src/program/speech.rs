//! Host-selected one-shot offline engine. No program path or arguments from X.
use super::{Empty, Program};
use crate::{child::Stop, Recognizer};
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// A trusted executable reading one mono 16 kHz PCM WAV on stdin and returning
/// UTF-8 on stdout. The host protects the executable and its dependencies.
/// Process supervision does not sandbox the engine.
pub struct ProcessRecognizer {
    engine: Program,
    limit: Duration,
}

impl ProcessRecognizer {
    pub fn open(executable: &Path, limit: Duration) -> Result<Self, String> {
        if limit.is_zero() || limit > super::LONGEST {
            return Err(
                "the recognition time limit must be more than zero and at most one hour".into(),
            );
        }
        Ok(Self {
            engine: Program::open(executable)?,
            limit,
        })
    }
}

impl Recognizer for ProcessRecognizer {
    fn recognize(
        &self,
        rate: u32,
        samples: &[i16],
        stopped: &dyn Fn() -> bool,
    ) -> io::Result<String> {
        let start = Instant::now();
        let check = || -> io::Result<()> {
            if stopped() {
                Err(ErrorKind::Interrupted.into())
            } else if start.elapsed() >= self.limit {
                Err(ErrorKind::TimedOut.into())
            } else {
                Ok(())
            }
        };
        check()?;
        if rate != 16000 {
            return Err(ErrorKind::Unsupported.into());
        }
        let wav = x_mic::dictation_wav(samples).map_err(|_| ErrorKind::InvalidInput)?;
        let dir = Empty::new()?;
        let mut cmd = Command::new(&self.engine.path);
        cmd.env_clear()
            .current_dir(&dir.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
            // SAPI needs both names. Do not inherit PATH or host credentials.
            let mut buf = [0u16; 32768];
            // SAFETY: buf is writable for the supplied number of UTF-16 units.
            let n = unsafe { GetSystemWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
            if n == 0 || n as usize >= buf.len() {
                return Err(ErrorKind::NotFound.into());
            }
            let root = std::ffi::OsString::from_wide(&buf[..n as usize]);
            cmd.env("SystemRoot", &root).env("windir", root);
        }
        check()?;
        let tree = Stop::default();
        let mut child = tree.start(&mut cmd)?.ok_or(ErrorKind::Interrupted)?;
        let mut input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        thread::scope(|scope| {
            // Keep the supervisor free even if the engine never reads or responds.
            // Kill before joining either pipe on every early exit.
            let run = || -> io::Result<String> {
                let writer =
                    thread::Builder::new().spawn_scoped(scope, move || input.write_all(&wav))?;
                let reader = thread::Builder::new().spawn_scoped(scope, move || {
                    let mut bytes = Vec::new();
                    output.take(65537).read_to_end(&mut bytes)?;
                    Ok::<_, io::Error>(bytes)
                })?;
                loop {
                    check()?;
                    if let Some(status) = tree.settle(&mut child)? {
                        if !status.success() {
                            return Err(ErrorKind::Other.into());
                        }
                        break;
                    }
                    thread::sleep(
                        Duration::from_millis(5).min(self.limit.saturating_sub(start.elapsed())),
                    );
                }
                writer.join().map_err(|_| ErrorKind::Other)??;
                let bytes = reader.join().map_err(|_| ErrorKind::Other)??;
                check()?;
                let text = String::from_utf8(bytes).map_err(|_| ErrorKind::InvalidData)?;
                if text.len() > 65536 || text.trim().is_empty() {
                    return Err(ErrorKind::InvalidData.into());
                }
                Ok(text)
            };
            let result = run();
            if result.is_err() {
                tree.now();
                let _ = child.wait()?;
            }
            result
        })
    }
}
