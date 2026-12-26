use std.system
use std.time
use std.voice

/// 一次本机听写的返回值。不得将截断的文本直接提交。
pub record Utterance {
    id: I64
    text: String
    capped: Bool
}

/// 本轮听写结果，不带音频内容。
pub choice Hearing {
    invalid
    device
    silent
    stalled
    empty
    done(value: Utterance)
}

/// 可信桌面的本地免按键听写。不申请网络，不转移音频文件。
strand Listener @1 {
    need audio: voice.Audio@1
    need speech: voice.Speech@1
    var last: I64 = 0

    /// 列出宿主允许选择的设备，不自动打开。
    tool devices() -> Result[List[voice.Device], system.SystemErr] {
        return speech.devices()
    }

    /// 一次调用只录一轮，停止通过宿主取消调用。关闭录音后才交给本机识别器。
    /// id: 递增的采集编号
    /// device: 确认过的设备及代号
    /// options: 停顿、录音时限和本地识别器
    tool listen(
        id: I64,
        device: voice.Device,
        options: voice.Options,
    ) -> Result[Hearing, system.SystemErr] uses fire {
        if id <= last or options.silence_ms == 0 or options.limit_ms > 120000 or voice.begin(
            id: id,
            now: 0,
            options: options,
        ).is_none() {
            return ok(Hearing.invalid)
        }
        match options.recognizer {
            remote(_) => {
                return ok(Hearing.invalid)
            }
            _ => {}
        }
        set last = id
        const ports = speech.devices()?
        if voice.select(devices: ports, wanted: some(device), recording: true) != some(device) {
            return ok(Hearing.device)
        }
        resource stream = fire audio.open(
            device: device,
            recording: true,
            format: voice.Format { rate: 16000, volume: 100 },
        )?
            compensate none
        var parts: List[Bytes] = []
        var size = 0
        var run = 0
        var heard = false
        var quiet = 0
        var capped = true
        const limit = options.limit_ms * 32
        const start = time.to_ns(time.monotonic()) / 1000000
        var received = start
        for index in 0..16384 {
            const now = time.to_ns(time.monotonic()) / 1000000
            if now - start >= options.limit_ms or (not heard and now - start >= 30000) {
                break
            }
            if now - received >= 2000 {
                audio.close(stream)
                return ok(Hearing.stalled)
            }
            const block = audio.capture(id: stream, timeout_ms: 50) else |why| {
                audio.close(stream)
                return err(why)
            }
            match block {
                disconnected => {
                    audio.close(stream)
                    return ok(Hearing.device)
                }
                idle => {
                    continue
                }
                samples(pcm, loud) => {
                    set received = now
                    if pcm.len() < 2 or pcm.len() % 2 != 0 {
                        audio.close(stream)
                        return ok(Hearing.device)
                    }
                    const left = limit - size
                    if pcm.len() > left {
                        parts.push(pcm.slice(start: 0, end: left))
                        if loud and run + left >= 4800 {
                            set heard = true
                        }
                        break
                    }
                    parts.push(pcm)
                    set size = size + pcm.len()
                    if loud {
                        set run = run + pcm.len()
                        set quiet = 0
                        if run >= 4800 {
                            set heard = true
                        }
                    } else {
                        set run = 0
                        set quiet = quiet + pcm.len()
                    }
                    if size >= limit or (not heard and size >= 960000) {
                        break
                    }
                    if heard and quiet >= options.silence_ms * 32 {
                        set capped = false
                        break
                    }
                }
            }
        }
        audio.close(stream)
        if not heard {
            return ok(Hearing.silent)
        }
        const body = fire speech.recognize(
            path: options.recognizer,
            rate: 16000,
            pcm: Bytes.join(parts),
        )?
            compensate none
        if body.trim().is_empty() {
            return ok(Hearing.empty)
        }
        return ok(Hearing.done(Utterance { id: id, text: body.trim(), capped: capped }))
    }
}
