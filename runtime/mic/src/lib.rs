//! 从系统默认的麦克风录音，给 IDE 的语音输入用。现在只支持 Windows，别的系统能编译，开始时报错。
pub mod pcm;
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(windows), path = "other.rs")]
mod system;

/// Use the installed local recognizer exclusively, with no network fallback.
pub fn transcribe_pcm(samples: &[i16]) -> Result<String, String> {
    transcribe(&dictation_wav(samples)?)
}

/// Encode a bounded mono 16 kHz recording for a local dictation worker.
pub fn dictation_wav(samples: &[i16]) -> Result<Vec<u8>, String> {
    if samples.is_empty() || samples.len() > LONGEST {
        return Err("invalid recording length".into());
    }
    Ok(wav(samples))
}

/// 语音识别服务通用的格式：16 kHz、单声道、16 位。
const RATE: u32 = 16_000;
/// 最长录 5 分钟，到时间自动停。
const LONGEST: usize = RATE as usize * 60 * 5;

/// 正在进行的录音。丢掉它就停止，录到的内容不要了。
pub struct Recording(system::Capture);

/// 用系统默认的麦克风开始录音。等麦克风打开才返回，蓝牙耳机可能要一两秒。
pub fn start() -> Result<Recording, String> {
    system::Capture::start(LONGEST).map(Recording)
}

impl Recording {
    /// 现在的音量，0.0 到 1.0，按分贝换算，适合直接画出来：安静时接近 0，正常说话约 0.5。
    /// 已经自动停下时是 0。
    pub fn level(&self) -> f32 {
        self.0.level()
    }

    /// 结束，返回 WAV：16 kHz、单声道、16 位。自动停下或者麦克风中途断开时，返回已经录到的部分。
    pub fn finish(self) -> Result<Vec<u8>, String> {
        let samples = self.0.finish()?;
        if samples.is_empty() {
            return Err("the recording is too short, so there is no sound".into());
        }
        Ok(wav(&samples))
    }
}

fn wav(samples: &[i16]) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    // PCM，一个声道。
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

/// 在本机听写 Recording::finish 返回的 WAV。同步调用，请放在后台线程。
pub fn transcribe(wav: &[u8]) -> Result<String, String> {
    #[cfg(windows)]
    return dictation::transcribe(wav);
    #[cfg(not(windows))]
    {
        let _ = wav;
        Err("dictation on this computer only works on Windows".into())
    }
}

#[cfg(windows)]
mod dictation;
