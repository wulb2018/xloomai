use std.voice

/// 桌面宿主的采集和编辑事件，音量为万分比。
pub choice InputEvent {
    level(volume: I64)
    finish(audible: Bool)
    cancel
    interrupt
    failed
    recognized(text: String, capped: Bool)
    local(value: Utterance)
    tick
}

/// append 只在收到首份有效转写时非空，send 不重复附加。
pub record InputReply {
    step: voice.Step
    append: String
    remaining_ms: I64
}

fn reply(step: voice.Step) -> InputReply {
    return InputReply { step: step, append: "", remaining_ms: 0 }
}

/// 最近 60 个采样的低分位数。只需判断第六分位是否超过音量减去余量。
fn above(samples: List[I64], volume: I64) -> Bool {
    if volume < 1300 {
        return false
    }
    if volume >= 4200 {
        return true
    }
    var count = 0
    for item in samples {
        if item <= volume - 900 {
            set count = count + 1
        }
    }
    return count > samples.len() / 6
}

/// 可信宿主按名称绑定识别器。空引擎名只表示已选的远程服务。
pub record CapturePlan {
    seconds: I64
    engine: String
    service: String
}

/// 只有采集完成且核准的录音才可交给这一识别器。时间单位为毫秒。
pub record Recognition {
    engine: String
    service: String
    timeout_ms: I64
    capped: Bool
    local_gain: I64
}

// 只在本机转写前提升弱声。以整段绝对峰值估算最接近半量程的整数倍数。
// 不压低强声，不逐块改变增益。此处只接收通过静音检查后的峰值。
fn gain_for_peak(peak: I64) -> I64 {
    const gain = (16384 + (peak / 2)) / peak
    if gain > 8 {
        return 8
    }
    if gain < 1 {
        return 1
    }
    return gain
}

/// 一窗一实例。只决定动作，不持有麦克风、模型或发送权限。
strand Dictate @1 {
    var active: Option[voice.Session] = none
    var latest: I64 = 0
    var samples: List[I64] = []
    var cursor: I64 = 0
    var sampled: I64 = -1
    var hits: I64 = 0
    var pending: String = ""
    var handed: Bool = false

    /// 录音开始时由可信桌面绑定已选择的识别策略。
    /// id: 本窗口递增轮号
    /// options: 停顿、采集上限和识别方式
    tool start(id: I64, options: voice.Options) -> Bool {
        return initialize(id: id, options: options)
    }

    /// 根据已保存的配置开始一轮。远程必须指定厂商与时限，本机不接受外部引擎路径。
    /// id: 窗口内递增轮号
    /// pause_ms: 等待停顿的毫秒数
    /// service: 已选择的远程厂商，空串为本机
    /// seconds: 远程采集时限，本机传零
    tool prepare(id: I64, pause_ms: I64, service: String, seconds: I64) -> CapturePlan {
        const denied = CapturePlan { seconds: 0, engine: "", service: "" }
        var plan = CapturePlan { seconds: seconds, engine: "", service: service }
        var route = voice.Recognizer.remote(service)
        if service.is_empty() {
            if seconds != 0 {
                return denied
            }
            set plan.seconds = 300
            set plan.engine = "dictate"
            set route = voice.Recognizer.offline(plan.engine)
        } else if seconds < 1 or seconds > 300 or service.trim() != service {
            return denied
        }
        const options = voice.Options {
            silence_ms: pause_ms,
            limit_ms: plan.seconds * 1000,
            recognizer: route,
        }
        if not initialize(id: id, options: options) {
            return denied
        }
        return plan
    }

    fn initialize(id: I64, options: voice.Options) -> Bool {
        if id <= latest {
            return false
        }
        const s = voice.begin(id: id, now: 0, options: options) else {
            return false
        }
        set active = copy(some(s))
        set latest = id
        set samples = copy([])
        set cursor = 0
        set sampled = -1
        set handed = false
        set hits = 0
        set pending = copy("")
        return true
    }

    /// 由受信采集端在设备正常关闭后调用一次，页面没有此入口。
    /// id: 本轮编号
    /// frames: 16 kHz 单声道样本数
    /// peak: 本轮最大绝对样本值
    /// capped: 是否达到单调时限或帧上限
    tool captured(id: I64, frames: I64, peak: I64, capped: Bool) -> Result[Recognition, String] {
        const item = active else {
            return err("没有进行中的录音。")
        }
        if id != latest or item.ended or handed or item.ready.is_some() {
            return err("本轮录音已结束。")
        }
        set handed = true
        var s = item
        const limit = s.options.limit_ms * 16
        if frames < 1 or frames > limit or peak < 64 or peak > 32768 {
            set s.ended = true
            set active = copy(some(s))
            return err("没有录到清晰的声音，请检查默认输入设备或手机连接。")
        }
        const cut = capped or frames == limit
        // 手动结束不要求先达到自动起声门槛。达到上限也只允许预览。
        if not s.recognizing or cut {
            set s.manual = true
        }
        set s.recognizing = true
        set active = copy(some(s))
        match s.options.recognizer {
            offline(engine) => {
                return ok(Recognition {
                    engine: engine,
                    service: "",
                    timeout_ms: 25000 + ((frames / 8000) * 1000),
                    capped: cut,
                    local_gain: gain_for_peak(peak),
                })
            }
            remote(service) => {
                return ok(
                    Recognition {
                        engine: "",
                        service: service,
                        timeout_ms: 90000,
                        capped: cut,
                        local_gain: 1,
                    },
                )
            }
            local_system => {
                return err("请使用已安装的独立听写组件。")
            }
        }
    }

    /// 返回本轮动作。失焦、编辑和撤销倒计时均阻止自动发送。
    /// id: 本轮编号
    /// ms: 距离开始的单调毫秒数
    /// event: 由宿主采集、识别和编辑器产生
    /// input_text: 当前输入框全文
    /// safe: 窗口可见、聚焦、未组词且允许提交
    tool update(id: I64, ms: I64, event: InputEvent, input_text: String, safe: Bool) -> InputReply {
        const item = active else {
            return reply(voice.Step.ignored)
        }
        if id != latest or item.ended {
            return reply(voice.Step.ignored)
        }
        var s = item
        var signal = voice.Signal.tick
        const changed = not safe or input_text != pending
        match event {
            level(volume) => {
                if s.recognizing or (ms >= 0 and ms == sampled) {
                    return reply(voice.Step.ignored)
                }
                set sampled = ms
                if volume < 0 or volume > 10000 {
                    set signal = voice.Signal.failed
                } else {
                    if samples.len() < 60 {
                        samples.push(volume)
                    } else {
                        set samples[cursor] = volume
                        set cursor = (cursor + 1) % 60
                    }
                    if above(samples: samples, volume: volume) {
                        if hits < 3 {
                            set hits = hits + 1
                        }
                    } else {
                        set hits = 0
                    }
                    const speaking = hits >= 3 or (hits > 0 and s.speech.is_some())
                    set signal = voice.Signal.sample(speaking)
                    if not speaking and s.speech.is_none() and s.options.silence_ms > 0 and ms >= 30000 {
                        set signal = voice.Signal.cancel
                    }
                }
            }
            finish(audible) => {
                if s.recognizing {
                    return reply(voice.Step.ignored)
                }
                // 手动结束由采集端核实本轮有声，短答不必满足自动结束门槛。
                if not audible {
                    set signal = voice.Signal.cancel
                } else {
                    if s.speech.is_none() {
                        set s.speech = some(ms)
                    }
                    set signal = voice.Signal.stop
                }
            }
            cancel => {
                set signal = voice.Signal.cancel
            }
            failed => {
                set signal = voice.Signal.failed
            }
            interrupt => {
                set signal = voice.Signal.edited
            }
            local(result) => {
                if result.id != id or s.recognizing or s.options.silence_ms == 0 {
                    return reply(voice.Step.ignored)
                }
                match s.options.recognizer {
                    remote(_) => {
                        return reply(voice.Step.ignored)
                    }
                    _ => {}
                }
                set s.recognizing = true
                if result.capped {
                    set s.manual = true
                }
                set signal = voice.Signal.transcript(result.text)
            }
            recognized(value, capped) => {
                if not s.recognizing or s.ready.is_some() {
                    return reply(voice.Step.ignored)
                }
                if capped {
                    set s.manual = true
                }
                set signal = voice.Signal.transcript(value)
            }
            tick => {}
        }
        if changed and signal != voice.Signal.cancel and signal != voice.Signal.failed {
            set s.manual = true
            if s.ready.is_some() {
                set signal = voice.Signal.edited
            }
        }
        const step = s.accept(id: id, now: ms, signal: signal)
        set active = copy(some(s))
        if s.ended {
            set pending = copy("")
        }
        var remaining = 0
        if not s.ended {
            match s.ready {
                some(since) => {
                    set remaining = 2000 - (ms - since)
                }
                none => {
                    if not s.recognizing and s.options.silence_ms > 0 {
                        match s.speech {
                            some(last) => {
                                if ms - last < s.options.silence_ms {
                                    set remaining = s.options.silence_ms - (ms - last)
                                }
                            }
                            none => {}
                        }
                    }
                }
            }
        }
        match signal {
            transcript(value) => {
                if step == voice.Step.countdown or step == voice.Step.review {
                    if step == voice.Step.countdown {
                        set pending = copy(value.trim())
                    }
                    return InputReply { step: step, append: value.trim(), remaining_ms: remaining }
                }
            }
            _ => {}
        }
        return InputReply { step: step, append: "", remaining_ms: remaining }
    }
}
