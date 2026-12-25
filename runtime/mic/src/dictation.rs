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

const TIMEOUT: &str = "Windows 本机听写超时";
const EMPTY: &str = "没有识别到语音";

pub(super) fn transcribe(wav: &[u8]) -> Result<String, String> {
    // 只接受本库生成的固定格式，包括两个长度字段。
    if !(46..=44 + LONGEST * 2).contains(&wav.len()) || !wav.len().is_multiple_of(2) {
        return Err("录音为空、过长或已损坏".into());
    }
    let mut header = super::wav(&[]);
    header[4..8].copy_from_slice(&(wav.len() as u32 - 8).to_le_bytes());
    header[40..44].copy_from_slice(&(wav.len() as u32 - 44).to_le_bytes());
    if wav[..44] != header[..] {
        return Err("录音损坏或格式不符，需要 16 kHz 单声道 16 位 PCM WAV".into());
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
        .map_err(|e| format!("无法启动听写线程：{e}"))?;
    rx.recv_timeout(limit).map_err(|e| match e {
        mpsc::RecvTimeoutError::Timeout => TIMEOUT.to_owned(),
        mpsc::RecvTimeoutError::Disconnected => "本机听写线程提前退出".into(),
    })?
}

fn recognize(pcm: &[u8], deadline: Instant) -> Result<String, String> {
    // SAFETY: 专用线程上初始化 COM，所有接口在 uninitialize 前释放。
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| format!("无法初始化本机听写：{e}"))?;
        let result = listen(pcm, deadline);
        CoUninitialize();
        result
    }
}

unsafe fn listen(pcm: &[u8], deadline: Instant) -> Result<String, String> {
    let fail = |e| format!("Windows 本机听写失败：{e}");
    let engine =
        |e| format!("无法使用 Windows 本机听写，请检查是否已安装对应语言的语音识别引擎：{e}");
    let input = SHCreateMemStream(Some(pcm)).ok_or("无法创建录音流")?;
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
                let phrase = phrase.map_err(|_| "听写结果包含无效文字")?;
                if !phrase.trim().is_empty() {
                    phrases.push(phrase.trim().to_owned());
                }
            }
        }
    }
    Err(TIMEOUT.into())
}
