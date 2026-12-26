use pulse.stage
use std.system
use std.voice

/// 无声输出端，只保留最后一段音效，供回放或离线导出。
strand Recorder @1 {
    /// 接收一段 PCM，不打开设备。
    give sounds: stage.Sounds@1
    var last: Bytes = "".bytes()

    weave {
        provide sounds = self
    }

    fn chime(device: voice.Device, pcm: Bytes) -> Result[Bool, system.SystemErr] uses fire {
        if not device.output or pcm.len() < 2 or pcm.len() > 32000 or pcm.len() % 2 != 0 {
            return ok(false)
        }
        set last = copy(pcm)
        return ok(true)
    }

    /// 读出最后一段单声道 16 kHz PCM。
    tool samples() -> Bytes {
        return last
    }
}
