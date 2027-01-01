//! 用 waveIn 接口录音。设备从打开到关闭都在同一个线程上，系统负责换算采样率。
use std::mem::size_of;
use std::ptr::{addr_of, null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Media::Audio::*;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

/// 一块 50 毫秒，音量也这么久更新一次。
const BLOCK: usize = crate::RATE as usize / 20;
/// 排队的块数，够 0.8 秒，电脑忙的时候不丢声音。
const BLOCKS: usize = 16;
/// 这么久没有送来声音，当作麦克风断开了。
const SILENT: u32 = 5_000;
/// 音量这么久没有更新就不算数了。
const STALE: Duration = Duration::from_millis(500);
/// 停下时最多等这么久。
const STOP: Duration = Duration::from_secs(1);

/// mmeapi.h 里的错误码，所在的模块没有引入。
const BAD_DEVICE: u32 = 2;
const ALLOCATED: u32 = 4;
const NO_DRIVER: u32 = 6;

const NO_MICROPHONE: &str = "no microphone was found; connect one and try again";
const LOST: &str =
    "the microphone sends no sound; it may be disconnected or in use by another program";

/// 两个线程共用。事件在有新的一块、或者要停下时触发。
struct Shared {
    event: HANDLE,
    stop: AtomicBool,
    recorded: Mutex<Recorded>,
}
#[derive(Default)]
struct Recorded {
    samples: Vec<i16>,
    /// 音量和算出它的时刻。
    level: Option<(f32, Instant)>,
}
// SAFETY: 事件句柄可以在任何线程上使用，其余字段本来就能共用。
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}
impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: 句柄由本对象独占，两个线程都放掉以后才关闭。
        unsafe { CloseHandle(self.event) };
    }
}

pub struct Capture {
    shared: Arc<Shared>,
    /// 录音线程的结果：中途断开的原因。线程结束、麦克风关上以后通道断开。
    ended: mpsc::Receiver<String>,
}

impl Capture {
    pub fn start(longest: usize) -> Result<Self, String> {
        if forbidden() {
            return Err(
                "the system does not allow recording; open Settings → Privacy & security → Microphone, turn on \"Microphone access\", \"Let apps access your microphone\" and \"Let desktop apps access your microphone\", then try again"
                    .into(),
            );
        }
        // SAFETY: 参数都是允许的空值，得到自动复位的事件。
        let event = unsafe { CreateEventW(null(), 0, 0, null()) };
        if event.is_null() {
            return Err(format!(
                "cannot start recording: {}",
                std::io::Error::last_os_error()
            ));
        }
        let shared = Arc::new(Shared {
            event,
            stop: AtomicBool::new(false),
            recorded: Default::default(),
        });
        let (opened, result) = mpsc::channel();
        let (end, ended) = mpsc::channel();
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("x-mic".into())
            .spawn(move || {
                let device = match Device::open(&worker) {
                    Ok(device) => device,
                    Err(e) => {
                        let _ = opened.send(Err(e));
                        return;
                    }
                };
                let _ = opened.send(Ok(()));
                if let Some(lost) = device.record(&worker, longest) {
                    let _ = end.send(lost);
                }
                // 先关上麦克风，再放掉 end。
                drop(device);
                drop(end);
            })
            .map_err(|e| format!("cannot start recording: {e}"))?;
        result
            .recv()
            .unwrap_or_else(|_| Err("the recording thread stopped unexpectedly".into()))?;
        Ok(Self { shared, ended })
    }
    pub fn level(&self) -> f32 {
        match self.shared.recorded.lock().unwrap().level {
            Some((level, at)) if at.elapsed() < STALE => level,
            _ => 0.0,
        }
    }
    pub fn finish(self) -> Result<Vec<i16>, String> {
        let lost = self.stop();
        let samples = std::mem::take(&mut self.shared.recorded.lock().unwrap().samples);
        match lost {
            Some(e) if samples.is_empty() => Err(e),
            _ => Ok(samples),
        }
    }
    /// 返回时麦克风已经关上。设备被拔掉或者被抢走时，系统的调用可能十几秒不返回，
    /// 不等它，由录音线程自己收尾。返回中途断开的原因。
    fn stop(&self) -> Option<String> {
        self.shared.stop.store(true, SeqCst);
        // SAFETY: 句柄在 shared 里有效。
        unsafe { SetEvent(self.shared.event) };
        let end = Instant::now() + STOP;
        let mut lost = None;
        loop {
            match self
                .ended
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            {
                Ok(e) => lost = Some(e),
                Err(mpsc::RecvTimeoutError::Disconnected) => return lost,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return lost.or_else(|| Some(LOST.into()));
                }
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // finish 已经等过了。
        if !self.shared.stop.load(SeqCst) {
            self.stop();
        }
    }
}

/// 交给系统填写的一块。系统记着它的地址，从准备到取消准备之间不能移动。
#[repr(C)]
struct Block {
    header: WAVEHDR,
    samples: [i16; BLOCK],
}

struct Device {
    handle: HWAVEIN,
    blocks: Vec<*mut Block>,
}

impl Device {
    fn open(shared: &Shared) -> Result<Self, String> {
        // SAFETY: 没有参数。
        if unsafe { waveInGetNumDevs() } == 0 {
            return Err(NO_MICROPHONE.into());
        }
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: crate::RATE,
            nAvgBytesPerSec: crate::RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut handle = null_mut();
        // SAFETY: format 在调用期间有效，事件句柄活得比设备久。
        check(unsafe {
            waveInOpen(
                &mut handle,
                WAVE_MAPPER,
                &format,
                shared.event as usize,
                0,
                CALLBACK_EVENT,
            )
        })?;
        let mut device = Self {
            handle,
            blocks: vec![],
        };
        for _ in 0..BLOCKS {
            let block = Box::into_raw(Box::new(Block {
                header: WAVEHDR::default(),
                samples: [0; BLOCK],
            }));
            // SAFETY: block 刚分配，还没有交给系统。登记进 blocks 以后由 Drop 负责归还。
            unsafe {
                (*block).header.lpData = addr_of!((*block).samples) as *mut u8;
                (*block).header.dwBufferLength = (BLOCK * 2) as u32;
                if let Err(e) = check(waveInPrepareHeader(
                    handle,
                    &raw mut (*block).header,
                    size_of::<WAVEHDR>() as u32,
                )) {
                    drop(Box::from_raw(block));
                    return Err(e);
                }
            }
            device.blocks.push(block);
            device.queue(block)?;
        }
        // SAFETY: handle 有效。
        check(unsafe { waveInStart(handle) })?;
        Ok(device)
    }

    fn queue(&self, block: *mut Block) -> Result<(), String> {
        // SAFETY: block 已经准备好，不在队列里。
        check(unsafe {
            waveInAddBuffer(
                self.handle,
                &raw mut (*block).header,
                size_of::<WAVEHDR>() as u32,
            )
        })
    }

    /// 录到要求停下、录满或者麦克风断开。断开时返回原因。
    fn record(&self, shared: &Shared, longest: usize) -> Option<String> {
        let mut next = 0;
        let mut lost = None;
        let mut full = false;
        while !shared.stop.load(SeqCst) && !full && lost.is_none() {
            // SAFETY: 事件句柄有效。
            if unsafe { WaitForSingleObject(shared.event, SILENT) } != WAIT_OBJECT_0 {
                lost = Some(LOST.to_owned());
            }
            while !full && self.take(next, shared, longest, &mut full) {
                if let Err(e) = self.queue(self.blocks[next]) {
                    lost.get_or_insert(e);
                    break;
                }
                next = (next + 1) % BLOCKS;
            }
        }
        // SAFETY: handle 有效。系统把没填满的块也还回来。
        unsafe { waveInReset(self.handle) };
        for i in 0..BLOCKS {
            if !self.take((next + i) % BLOCKS, shared, longest, &mut full) {
                break;
            }
        }
        shared.recorded.lock().unwrap().level = None;
        lost
    }

    /// 第 `i` 块录好时取走里面的声音，返回有没有录好。录满 `longest` 以后多出来的不要。
    fn take(&self, i: usize, shared: &Shared, longest: usize, full: &mut bool) -> bool {
        let block = self.blocks[i];
        // SAFETY: 标志由系统改写，所以每次都重新读。写着做完时，系统已经不再碰这一块。
        let samples = unsafe {
            let flags = addr_of!((*block).header.dwFlags);
            if flags.read_unaligned() & WHDR_DONE == 0 {
                return false;
            }
            let bytes = addr_of!((*block).header.dwBytesRecorded).read_unaligned();
            let len = (bytes as usize / 2).min(BLOCK);
            std::slice::from_raw_parts(addr_of!((*block).samples).cast(), len)
        };
        let mut recorded = shared.recorded.lock().unwrap();
        let room = longest - recorded.samples.len();
        let kept = &samples[..samples.len().min(room)];
        recorded.samples.extend_from_slice(kept);
        recorded.level = Some((level(samples), Instant::now()));
        *full = recorded.samples.len() == longest;
        true
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: 先收回全部的块，再取消准备、关闭设备。取消不了的块系统可能还在用，宁可不释放。
        unsafe {
            waveInReset(self.handle);
            for &block in &self.blocks {
                let header = &raw mut (*block).header;
                if waveInUnprepareHeader(self.handle, header, size_of::<WAVEHDR>() as u32) == 0 {
                    drop(Box::from_raw(block));
                }
            }
            waveInClose(self.handle);
        }
    }
}

/// 均方根换算成分贝，-60 dB 以下是 0。
fn level(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
    let rms = (sum / samples.len() as f64).sqrt() / 32768.0;
    ((20.0 * rms.log10() + 60.0) / 60.0).clamp(0.0, 1.0) as f32
}

fn check(code: u32) -> Result<(), String> {
    match code {
        0 => Ok(()),
        BAD_DEVICE | NO_DRIVER => Err(NO_MICROPHONE.into()),
        ALLOCATED => {
            Err("another program is using the microphone; close that program and try again".into())
        }
        _ => {
            let mut text = [0u16; 256];
            // SAFETY: 缓冲区长度和传入的一致。
            unsafe { waveInGetErrorTextW(code, text.as_mut_ptr(), text.len() as u32) };
            let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
            let text = String::from_utf16_lossy(&text[..end]);
            Err(format!(
                "cannot open the microphone: {} ({code})",
                text.trim()
            ))
        }
    }
}

/// 系统设置里关掉了麦克风。关掉时有的系统打不开设备，有的只给静音，所以先看设置。
pub(super) fn forbidden() -> bool {
    let all = w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone");
    let desktop = w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\\NonPackaged");
    denied(HKEY_LOCAL_MACHINE, all)
        || denied(HKEY_CURRENT_USER, all)
        || denied(HKEY_CURRENT_USER, desktop)
}

fn denied(root: HKEY, path: *const u16) -> bool {
    let mut value = [0u16; 16];
    let mut size = size_of::<[u16; 16]>() as u32;
    // SAFETY: 路径以零结尾，缓冲区长度和传入的一致。
    let code = unsafe {
        RegGetValueW(
            root,
            path,
            w!("Value"),
            RRF_RT_REG_SZ,
            null_mut(),
            value.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let end = value.iter().position(|c| *c == 0).unwrap_or(value.len());
    code == ERROR_SUCCESS && String::from_utf16_lossy(&value[..end]) == "Deny"
}
