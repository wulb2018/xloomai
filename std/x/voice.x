use std.window
use std.system

/// 音频设备标识只在一次设备清单内有效。
pub record Device {
    id: Bytes
    epoch: I64
    label: String
    is_default: Bool
    input: Bool
    output: Bool
}

/// 选择系统默认或仍在清单中的指定设备，不因设备消失偷偷换源。
pub fn select(devices: List[Device], wanted: Option[Device], recording: Bool) -> Option[Device] {
    var found: Option[Device] = none
    for d in devices {
        if d.id.len() == 0 or d.epoch <= 0 {
            continue
        }
        if (recording and not d.input) or (not recording and not d.output) {
            continue
        }
        const accepted = match wanted {
            some(item) => item.id == d.id and item.epoch == d.epoch
            none => d.is_default
        }
        if accepted {
            if found.is_some() {
                return none
            }
            set found = some(d)
        }
    }
    return found
}

/// 明确选择识别路径。没有自动回退。
pub choice Recognizer {
    local_system
    offline(engine: String)
    remote(service: String)
}

/// 录音时间上限与停顿策略。
pub record Options {
    silence_ms: I64
    limit_ms: I64
    recognizer: Recognizer
}

/// 一次连续听写，时间来自同一单调时钟。
pub record Session {
    id: I64
    options: Options
    started: I64
    latest: I64
    speech: Option[I64]
    recognizing: Bool
    manual: Bool
    ready: Option[I64]
    ended: Bool
}

/// 返回动作，调用方只能在 send 时提交本次未改动的草稿。
pub choice Step {
    wait_more
    recognize
    review
    countdown
    send
    cancelled
    ignored
}

/// 录音、转写和草稿事件。
pub choice Signal {
    sample(voice: Bool)
    tick
    stop
    failed
    cancel
    edited
    lost_focus
    transcript(value: String)
}

/// silence_ms 为 0 表示手动模式，其他情况取 3000、5000 或 8000。
pub fn begin(id: I64, now: I64, options: Options) -> Option[Session] {
    const delay = options.silence_ms
    if id <= 0 or now < 0 or options.limit_ms <= 0 or options.limit_ms > 300000 {
        return none
    }
    if delay != 0 and delay != 3000 and delay != 5000 and delay != 8000 {
        return none
    }
    match options.recognizer {
        remote(service) => {
            if service.trim().is_empty() {
                return none
            }
        }
        offline(engine) => {
            if engine.trim().is_empty() {
                return none
            }
        }
        local_system => {}
    }
    return some(
        Session {
            id: id,
            options: options,
            started: now,
            latest: now,
            speech: none,
            recognizing: false,
            manual: delay == 0,
            ready: none,
            ended: false,
        },
    )
}

/// 每条信号携带本轮编号。失焦、编辑、超时或命令文本都不自动提交。
pub fn (var s: Session) accept(id: I64, now: I64, signal: Signal) -> Step {
    if id != s.id or s.ended {
        return Step.ignored
    }
    if signal == Signal.failed or signal == Signal.cancel or now < s.latest {
        set s.ended = true
        return Step.cancelled
    }
    set s.latest = now
    if signal == Signal.edited or signal == Signal.lost_focus {
        set s.manual = true
        if s.ready.is_some() {
            set s.ended = true
            return Step.review
        }
        return Step.wait_more
    }
    match s.ready {
        some(since) => {
            if signal == Signal.tick and now - since >= 2000 {
                set s.ended = true
                return Step.send
            }
            return Step.ignored
        }
        none => {}
    }
    if s.recognizing {
        match signal {
            transcript(value) => {
                const body = value.trim()
                if body.is_empty() {
                    set s.ended = true
                    return Step.cancelled
                }
                if s.manual or body.starts_with("/") or body.starts_with("／") {
                    set s.ended = true
                    return Step.review
                }
                set s.ready = some(now)
                return Step.countdown
            }
            _ => {
                return Step.ignored
            }
        }
    }
    const expired = now - s.started >= s.options.limit_ms
    if signal == Signal.stop or expired {
        set s.manual = true
        if s.speech.is_none() {
            set s.ended = true
            return Step.cancelled
        }
        set s.recognizing = true
        return Step.recognize
    }
    if signal == Signal.sample(true) {
        set s.speech = some(now)
    }
    const last = s.speech else {
        return Step.wait_more
    }
    if signal == Signal.sample(
        false,
    ) and s.options.silence_ms > 0 and now - last >= s.options.silence_ms {
        set s.recognizing = true
        return Step.recognize
    }
    return Step.wait_more
}

/// 单声道 16 位有符号小端 PCM，按设备支持的采样率开流。
pub record Format {
    rate: I64
    volume: I64
}

/// 空输入、静音、设备断开分别处理。
pub choice Capture {
    samples(pcm: Bytes, voice: Bool)
    idle
    disconnected
}

/// 每个设备资源只在本次打开期间有效。
pub distinct StreamId = I64

/// 平台声音入口，播放与录音须分别授权。
pub interface Audio @1 resource {
    fn open(
        device: Device,
        recording: Bool,
        format: Format,
    ) -> Result[StreamId, system.SystemErr] uses fire
    fn capture(id: StreamId, timeout_ms: I64) -> Result[Capture, system.SystemErr]
    fn play(id: StreamId, pcm: Bytes) -> Result[I64, system.SystemErr] uses fire
    fn close(id: StreamId)
}

/// 设备清单、识别和网络上传分开授权。
pub interface Speech @1 {
    fn devices() -> Result[List[Device], system.SystemErr]
    fn recognize(
        path: Recognizer,
        rate: I64,
        pcm: Bytes,
    ) -> Result[String, system.SystemErr] uses fire
}

/// 用户手势只触发一次具体操作。
pub record Gesture {
    id: window.WindowId
    sequence: I64
}

/// 本地桌面编辑与快捷键，拒绝读入后台窗口。
pub interface Input @1 {
    fn paste(gesture: Gesture) -> Result[String, system.SystemErr] uses fire
    fn copy_text(gesture: Gesture, value: String) -> Result[Unit, system.SystemErr] uses fire
    fn register(id: window.WindowId, shortcut: String) -> Result[I64, system.SystemErr] uses fire
    fn unregister(
        id: window.WindowId,
        registration: I64,
    ) -> Result[Unit, system.SystemErr] uses fire
}

/// 无物理采样或采样全零时不得视为有效人声。语音判断还需要设备侧检测。
pub fn usable(pcm: Bytes) -> Bool {
    if pcm.len() < 2 or pcm.len() > 4194304 or pcm.len() % 2 != 0 {
        return false
    }
    for i in 0..pcm.len() {
        if pcm.get(i).unwrap_or(0) != 0 {
            return true
        }
    }
    return false
}

/// 剪贴板和全局快捷键的客户端状态。宿主另验真实窗口身份和焦点。
pub record Controls {
    id: window.WindowId
    focused: Bool
    gesture: I64
    registration: Option[I64]
}

/// 防止旧窗口、失焦或同手势重复申请。
pub fn (var c: Controls) take(request: Gesture) -> Bool {
    if not c.focused or c.id.value <= 0 or c.id != request.id or request.sequence <= c.gesture or request.sequence <= 0 {
        return false
    }
    set c.gesture = request.sequence
    return true
}

/// 新快捷键注册成功后再交还旧编号。冲突时保留原注册。
pub fn (var c: Controls) replace(id: window.WindowId, registration: I64) -> Option[I64] {
    if id != c.id or id.value <= 0 or registration <= 0 or c.registration == some(registration) {
        return none
    }
    const old = c.registration
    set c.registration = some(registration)
    return old
}
