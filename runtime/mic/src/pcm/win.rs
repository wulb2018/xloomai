//! Explicit WinMM endpoint. Never open WAVE_MAPPER for a stale selection.
use super::*;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Media::Audio::*,
    System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject},
};
pub struct WinMm {
    index: u32,
    record: bool,
    name: String,
}
impl WinMm {
    fn label(index: u32, record: bool) -> io::Result<String> {
        if index == WAVE_MAPPER {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // SAFETY: capabilities are copied before the stack record goes away.
        let name = unsafe {
            if record {
                let mut c = WAVEINCAPSW::default();
                check(waveInGetDevCapsW(
                    index as usize,
                    &mut c,
                    size_of::<WAVEINCAPSW>() as u32,
                ))?;
                c.szPname
            } else {
                let mut c = WAVEOUTCAPSW::default();
                check(waveOutGetDevCapsW(
                    index as usize,
                    &mut c,
                    size_of::<WAVEOUTCAPSW>() as u32,
                ))?;
                c.szPname
            }
        };
        Ok(String::from_utf16_lossy(
            &name[..name.iter().position(|x| *x == 0).unwrap_or(name.len())],
        ))
    }
    pub fn enumerate(record: bool) -> Vec<Port> {
        let count = unsafe {
            if record {
                waveInGetNumDevs()
            } else {
                waveOutGetNumDevs()
            }
        };
        (0..count)
            .filter_map(|index| {
                let name = Self::label(index, record).ok()?;
                let mut id = index.to_le_bytes().to_vec();
                id.push(record as u8);
                Some(Port {
                    id,
                    label: name.clone(),
                    default: false,
                    input: record,
                    output: !record,
                    device: Arc::new(Self {
                        index,
                        record,
                        name,
                    }),
                })
            })
            .collect()
    }
}
fn check(code: u32) -> io::Result<()> {
    match code {
        0 => Ok(()),
        2 | 6 => Err(io::ErrorKind::NotConnected.into()),
        4 => Err(io::ErrorKind::ResourceBusy.into()),
        8 => Err(io::ErrorKind::Unsupported.into()),
        _ => Err(io::ErrorKind::Other.into()),
    }
}
const SIZE: u32 = size_of::<WAVEHDR>() as u32;
// At 16 kHz three more 128 ms blocks can fill while the first awaits a read.
// Playback still submits one block at a time.
const INPUT_BLOCKS: usize = 4;
struct Block {
    header: WAVEHDR,
    samples: [i16; 2048],
}
struct Pcm {
    event: HANDLE,
    handle: HANDLE,
    blocks: Vec<*mut Block>,
    head: usize,
    record: bool,
    busy: bool,
    queued: std::time::Instant,
}
// SAFETY: operation requires an exclusive borrow and the event, blocks and
// device are owned by this stream. WinMM has no thread-affinity requirement.
unsafe impl Send for Pcm {}
impl Device for WinMm {
    fn open(&self, record: bool, rate: u32) -> io::Result<Box<dyn Stream>> {
        if !(8000..=192000).contains(&rate) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if record != self.record || Self::label(self.index, record)? != self.name {
            return Err(io::ErrorKind::NotConnected.into());
        }
        if record && crate::system::forbidden() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate.checked_mul(2).ok_or(io::ErrorKind::InvalidInput)?,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // SAFETY: pointers remain valid until reset and unprepare. A pending
        // buffer is never borrowed by Rust while the driver can write it.
        unsafe {
            let event = CreateEventW(null(), 0, 0, null());
            if event.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut handle = null_mut();
            let code = if record {
                waveInOpen(
                    &mut handle,
                    self.index,
                    &format,
                    event as usize,
                    0,
                    CALLBACK_EVENT,
                )
            } else {
                waveOutOpen(
                    &mut handle,
                    self.index,
                    &format,
                    event as usize,
                    0,
                    CALLBACK_EVENT,
                )
            };
            if code != 0 {
                CloseHandle(event);
                check(code)?;
            }
            let count = if record { INPUT_BLOCKS } else { 1 };
            let mut pcm = Box::new(Pcm {
                event,
                handle,
                blocks: Vec::with_capacity(count),
                head: 0,
                record,
                busy: false,
                queued: std::time::Instant::now(),
            });
            for _ in 0..count {
                let block = Box::into_raw(Box::new(Block {
                    header: WAVEHDR::default(),
                    samples: [0; 2048],
                }));
                (*block).header.lpData = std::ptr::addr_of_mut!((*block).samples).cast();
                (*block).header.dwBufferLength = 4096;
                let header = &raw mut (*block).header;
                let code = if record {
                    waveInPrepareHeader(handle, header, SIZE)
                } else {
                    waveOutPrepareHeader(handle, header, SIZE)
                };
                if let Err(err) = check(code) {
                    drop(Box::from_raw(block));
                    return Err(err);
                }
                // Drop owns every prepared header, even on a partial open.
                pcm.blocks.push(block);
                if record {
                    pcm.queue(block)?;
                }
            }
            if record {
                check(waveInStart(handle))?;
            }
            Ok(pcm)
        }
    }
}
impl Pcm {
    fn queue(&mut self, block: *mut Block) -> io::Result<()> {
        unsafe {
            let header = &raw mut (*block).header;
            if self.record {
                (*header).dwBytesRecorded = 0;
                check(waveInAddBuffer(self.handle, header, SIZE))?
            } else {
                ResetEvent(self.event);
                check(waveOutWrite(self.handle, header, SIZE))?
            }
        }
        self.busy = true;
        self.queued = std::time::Instant::now();
        Ok(())
    }
    fn ready(&mut self, ms: u32) -> io::Result<bool> {
        if !self.busy {
            return Ok(true);
        }
        match unsafe { WaitForSingleObject(self.event, ms) } {
            // Input notifications can coalesce. The oldest header may already
            // be complete even if a previous poll consumed the only wakeup.
            WAIT_TIMEOUT if self.record => {}
            WAIT_TIMEOUT if self.queued.elapsed() < std::time::Duration::from_secs(5) => {
                return Ok(false);
            }
            WAIT_OBJECT_0 => {}
            _ => return Err(io::ErrorKind::NotConnected.into()),
        }
        let block = self.blocks[self.head];
        let flags = unsafe { std::ptr::read_unaligned(&raw const (*block).header.dwFlags) };
        self.busy = flags & WHDR_DONE == 0;
        if self.busy && self.queued.elapsed() >= std::time::Duration::from_secs(5) {
            return Err(io::ErrorKind::NotConnected.into());
        }
        Ok(!self.busy)
    }
}
impl Stream for Pcm {
    fn capture(&mut self) -> io::Result<Option<Vec<i16>>> {
        if !self.record {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        // A previous malformed completion or failed requeue retires the stream.
        if !self.busy {
            return Err(io::ErrorKind::NotConnected.into());
        }
        if !self.ready(0)? {
            return Ok(None);
        }
        let block = self.blocks[self.head];
        let b = unsafe { &*block };
        let bytes = b.header.dwBytesRecorded as usize;
        let n = bytes / 2;
        if n == 0 || bytes % 2 != 0 || n > b.samples.len() {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let data = b.samples[..n].to_vec();
        self.queue(block)?;
        self.head = (self.head + 1) % self.blocks.len();
        Ok(Some(data))
    }
    fn play(&mut self, data: &[i16]) -> io::Result<usize> {
        if self.record {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if data.is_empty() || !self.ready(0)? {
            return Ok(0);
        }
        let block = self.blocks[0];
        let b = unsafe { &mut *block };
        let n = data.len().min(b.samples.len());
        b.samples[..n].copy_from_slice(&data[..n]);
        b.header.dwBufferLength = (2 * n) as u32;
        self.queue(block)?;
        Ok(n)
    }
}
impl Drop for Pcm {
    fn drop(&mut self) {
        // SAFETY: reset returns buffers to their owner. If a driver still owns
        // the header, never free its storage or reuse its event.
        unsafe {
            if self.record {
                waveInReset(self.handle);
            } else {
                let _ = self.ready(300);
                waveOutReset(self.handle);
            }
            let handle = self.handle;
            let record = self.record;
            self.blocks.retain(|&block| {
                let header = &raw mut (*block).header;
                let code = if record {
                    waveInUnprepareHeader(handle, header, SIZE)
                } else {
                    waveOutUnprepareHeader(handle, header, SIZE)
                };
                if code == 0 {
                    drop(Box::from_raw(block));
                }
                code != 0
            });
            let closed = if record {
                waveInClose(handle)
            } else {
                waveOutClose(handle)
            };
            if closed == 0 {
                for block in self.blocks.drain(..) {
                    drop(Box::from_raw(block));
                }
                CloseHandle(self.event);
            }
        }
    }
}
