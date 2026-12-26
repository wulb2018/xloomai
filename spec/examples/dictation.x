use std.voice
use std.system
use std.time

/// 听写结果和草稿操作。
pub record Draft {
    text: String
    step: voice.Step
}

/// 在一条线上处理一轮听写。音频和编辑框由调用方管理。
strand Dictation @1 {
    need speech: voice.Speech@1
    var active: Option[voice.Session] = none
    var requested: I64 = 0
    var latest: I64 = 0

    /// 开启新轮，调用者只可显式选择远端服务。
    /// id: 正递增编号
    /// options: 停顿、时限和识别路径
    tool start(id: I64, options: voice.Options) -> Bool {
        if id <= latest {
            return false
        }
        const initial = voice.begin(
            id: id,
            now: time.to_ns(time.monotonic()) / 1000000,
            options: options,
        ) else {
            return false
        }
        set active = copy(some(initial))
        set latest = id
        return true
    }

    /// 投递编辑、时间及录音状态，听写结果只能来自识别提供方。
    /// id: 本次编号
    /// signal: 输入信号
    tool update(id: I64, signal: voice.Signal) -> voice.Step {
        match signal {
            transcript(_) => {
                return voice.Step.ignored
            }
            _ => {}
        }
        const item = active else {
            return voice.Step.ignored
        }
        var state = item
        const step = state.accept(
            id: id,
            now: time.to_ns(time.monotonic()) / 1000000,
            signal: signal,
        )
        set active = copy(some(state))
        return step
    }

    /// 只提交一次合格的短片段。网络服务必须在本轮开始时明确选定并由宿主复核。
    /// id: 当前轮次
    /// pcm: 单声道 16 kHz、16 位 PCM
    tool transcribe(id: I64, pcm: Bytes) -> Result[Option[Draft], system.SystemErr] uses fire {
        const initial = active else {
            return ok(none)
        }
        if initial.id != id or requested == id or initial.ended or not initial.recognizing or not voice.usable(
            pcm,
        ) {
            return ok(none)
        }
        set requested = id
        const body = fire speech.recognize(path: initial.options.recognizer, rate: 16000, pcm: pcm)?
            compensate none
        const current = active else {
            return ok(none)
        }
        if current.id != id or current.ended {
            return ok(none)
        }
        var state = current
        const step = state.accept(
            id: id,
            now: time.to_ns(time.monotonic()) / 1000000,
            signal: voice.Signal.transcript(body),
        )
        set active = copy(some(state))
        if step != voice.Step.countdown and step != voice.Step.review {
            return ok(none)
        }
        return ok(some(Draft { text: body, step: step }))
    }
}
