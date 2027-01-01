//! 只向进程内 SAPI 传入内存流，不使用共享识别器或默认录音设备。
use super::{LONGEST, RATE};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::core::{IUnknown, Interface, GUID, PCWSTR, PWSTR};
use windows::Win32::Media::{Audio::WAVEFORMATEX, Speech::*};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHCreateMemStream;

// Windows SDK sapi.h 的 SPDFID_WaveFormatEx。
const WAVE_FORMAT: GUID = GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);

const TIMEOUT: &str = "Windows dictation timed out";
const EMPTY: &str = "no speech was recognized";

pub(super) fn transcribe(wav: &[u8]) -> Result<String, String> {
    // 只接受本库生成的固定格式，包括两个长度字段。
    if !(46..=44 + LONGEST * 2).contains(&wav.len()) || !wav.len().is_multiple_of(2) {
        return Err("the recording is empty, too long or damaged".into());
    }
    let mut header = super::wav(&[]);
    header[4..8].copy_from_slice(&(wav.len() as u32 - 8).to_le_bytes());
    header[40..44].copy_from_slice(&(wav.len() as u32 - 44).to_le_bytes());
    if wav[..44] != header[..] {
        return Err("the recording is damaged or has the wrong format; expected a 16 kHz mono 16-bit PCM WAV".into());
    }
    let pcm = wav[44..].to_vec();
    if pcm.iter().all(|&b| b == 0) {
        return Err(EMPTY.into());
    }
    // COM 初始化、引擎调用和释放也可能阻塞。让调用者的期限覆盖整个过程。
    let limit = Duration::from_secs(20 + pcm.len() as u64 / RATE as u64);
    let deadline = Instant::now() + limit;
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("x-mic-sapi".into())
        .spawn(move || {
            let _ = tx.send(recognize(&pcm, deadline));
        })
        .map_err(|e| format!("cannot start the dictation thread: {e}"))?;
    rx.recv_timeout(limit).map_err(|e| match e {
        mpsc::RecvTimeoutError::Timeout => TIMEOUT.to_owned(),
        mpsc::RecvTimeoutError::Disconnected => "the dictation thread stopped early".into(),
    })?
}

fn recognize(pcm: &[u8], deadline: Instant) -> Result<String, String> {
    // SAFETY: 专用线程上初始化 COM，所有接口在 uninitialize 前释放。
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| format!("cannot prepare dictation: {e}"))?;
        let result = listen(pcm, deadline);
        CoUninitialize();
        result
    }
}

unsafe fn listen(pcm: &[u8], deadline: Instant) -> Result<String, String> {
    let fail = |e| format!("Windows dictation failed: {e}");
    let engine = |e| {
        format!("cannot use Windows dictation; check that the speech recognition engine for this language is installed: {e}")
    };
    let input = SHCreateMemStream(Some(pcm)).ok_or("cannot create the audio stream")?;
    let stream: ISpStream =
        CoCreateInstance(&SpStream, None, CLSCTX_INPROC_SERVER).map_err(fail)?;
    let format = WAVEFORMATEX {
        wFormatTag: 1,
        nChannels: 1,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    stream
        .SetBaseStream(&input, &WAVE_FORMAT, &format)
        .map_err(fail)?;
    let recognizer: ISpRecognizer =
        CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_INPROC_SERVER).map_err(engine)?;
    recognizer.SetInput(&stream, false).map_err(engine)?;
    let ctx = recognizer.CreateRecoContext().map_err(engine)?;
    ctx.SetNotifyWin32Event().map_err(fail)?;
    // sapi.h 的 SPFEI 宏要求带上两个保留位。
    let events = (1u64 << SPEI_RESERVED1.0)
        | (1 << SPEI_RESERVED2.0)
        | (1 << SPEI_RECOGNITION.0)
        | (1 << SPEI_END_SR_STREAM.0);
    ctx.SetInterest(events, events).map_err(fail)?;
    let grammar = ctx.CreateGrammar(1).map_err(engine)?;
    grammar
        .LoadDictation(PCWSTR::null(), SPLO_STATIC)
        .map_err(engine)?;
    grammar.SetDictationState(SPRS_ACTIVE).map_err(engine)?;

    let mut phrases = Vec::new();
    while Instant::now() < deadline {
        let mut event = SPEVENT::default();
        let mut count = 0;
        ctx.GetEvents(1, &mut event, &mut count).map_err(fail)?;
        if count == 0 {
            ctx.WaitForNotifyEvent(250).map_err(fail)?;
            continue;
        }
        let kind = event._bitfield & 0xffff;
        if kind == SPEI_END_SR_STREAM.0 {
            return if phrases.is_empty() {
                Err(EMPTY.into())
            } else {
                Ok(phrases.join(" "))
            };
        }
        // SPEI_RECOGNITION 的 lParam 把一个 COM 引用交给接收方。
        if kind == SPEI_RECOGNITION.0
            && event._bitfield >> 16 == SPET_LPARAM_IS_OBJECT.0
            && event.lParam.0 != 0
        {
            let object = IUnknown::from_raw(event.lParam.0 as _);
            let result: ISpRecoResult = object.cast().map_err(fail)?;
            let mut text = PWSTR::null();
            result
                .GetText(0, SPPR_ALL_ELEMENTS.0 as u32, true, &mut text, None)
                .map_err(fail)?;
            if !text.is_null() {
                let phrase = text.to_string();
                CoTaskMemFree(Some(text.0.cast()));
                let phrase = phrase.map_err(|_| "the dictation result has invalid text")?;
                if !phrase.trim().is_empty() {
                    phrases.push(phrase.trim().to_owned());
                }
            }
        }
    }
    Err(TIMEOUT.into())
}
