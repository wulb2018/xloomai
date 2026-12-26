use std.voice
use std.system

/// Host supplies a synthetic PCM catalog and no recognition providers.
strand Virtual @1 {
    need audio: voice.Audio@1
    need speech: voice.Speech@1

    /// Enumerate without opening a stream.
    tool devices() -> Result[List[voice.Device], system.SystemErr] {
        return speech.devices()
    }

    /// Record from the explicitly chosen virtual stream.
    /// device: Current catalog entry.
    /// volume: Gain in percent.
    tool sample(
        device: voice.Device,
        volume: I64,
    ) -> Result[voice.Capture, system.SystemErr] uses fire {
        resource stream = fire audio.open(
            device: device,
            recording: true,
            format: voice.Format { rate: 16000, volume: volume },
        )?
            compensate none
        const result = audio.capture(id: stream, timeout_ms: 0)
        audio.close(stream)
        return result
    }

    /// Check that a partial write is returned to the caller.
    /// device: Current catalog entry.
    tool output(device: voice.Device) -> Result[I64, system.SystemErr] uses fire {
        resource stream = fire audio.open(
            device: device,
            recording: false,
            format: voice.Format { rate: 16000, volume: 100 },
        )?
            compensate none
        const result = fire audio.play(id: stream, pcm: "abcd".bytes())
            compensate none
        audio.close(stream)
        return result
    }
}
