// 引擎的嵌套状态和两个可叠加的音量策略。与 PerfTuner 共用 36 字节。
record AudioFlags {
    muted: Bool
    speaking: Bool
}

record AudioState {
    flags: AudioFlags
    channels: U16
}

/// 引擎的音频状态和音量。
membrane Mixer @1 {
    from shared "Local\\x_portal_engine"
    field current: AudioState at 16 read
    field snapshot: AudioState at 20 write
    field volume: F32 at 32 write layered
}

/// 有人说话时调低背景音量，保留这一刻的状态。
strand Voice @1 {
    need mixer: Mixer@1
    weave {
        const state = mixer.current
        mixer.snapshot <~ state
        if state.flags.speaking == true {
            mixer.volume <~ 0.5
        }
    }
}

/// 静音优先于背景音量调整。
strand Mute @1 {
    need audio: Mixer@1
    weave {
        if audio.current.flags.muted == true {
            audio.volume <~ 0.0
        }
        wait 100ms
    }
}
