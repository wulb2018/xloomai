use pulse.stage
use std.system
use std.voice

/// 将一次性声音交给标准播放接口。仅需输出权限。
strand Playback @1 {
    need audio: voice.Audio@1
    /// 受控短音效。
    give sounds: stage.Sounds@1

    weave {
        provide sounds = self
    }

    fn chime(device: voice.Device, pcm: Bytes) -> Result[Bool, system.SystemErr] uses fire {
        if not device.output or pcm.len() < 2 or pcm.len() > 32000 or pcm.len() % 2 != 0 {
            return ok(false)
        }
        resource stream = fire audio.open(
            device: device,
            recording: false,
            format: voice.Format { rate: 16000, volume: 50 },
        )?
            compensate none
        var offset = 0
        for attempt in 0..8 {
            const block = pcm.slice(start: offset, end: pcm.len())
            const accepted = fire audio.play(id: stream, pcm: block)
                compensate none
            match accepted {
                err(why) => {
                    audio.close(stream)
                    return err(why)
                }
                ok(n) => {
                    if n <= 0 or n > block.len() / 2 {
                        break
                    }
                    set offset = offset + (n * 2)
                    if offset == pcm.len() {
                        break
                    }
                }
            }
        }
        audio.close(stream)
        return ok(offset == pcm.len())
    }
}
