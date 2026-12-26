use pulse
use pulse.stage
use std.graphics
use std.system
use std.time
use std.voice
use std.window

/// 每帧时长包含输入轮询、绘制等待和声音提交。
pub record Report {
    world: pulse.World
    reason: String
    presented: I64
    short_audio: I64
    frame_us: List[I64]
    inputs: List[pulse.Input]
}

/// 光轨。左右键移动挡板，最小化时暂停。
strand Trails @1 {
    need gpu: graphics.Graphics@1
    need sounds: stage.Sounds@1

    /// 在一个调用里运行场景。未选择输出设备时静音。
    tool run(
        steps: I64 in 1..=600,
        device: Option[voice.Device],
    ) -> Result[Report, system.SystemErr | pulse.Problem] uses fire {
        var w = pulse.start([
            pulse.Body { x: 480, y: 526, dx: 3, dy: 4 },
            pulse.Body { x: 704, y: 84, dx: -2, dy: 3 },
            pulse.Body { x: 132, y: 264, dx: 4, dy: -5 },
        ])?
        const theme = stage.load(
            generation: 1,
            colors: [1113325311, 1935669247],
            hit: stage.tone(),
        ) else {
            return err(pulse.Problem.asset)
        }
        var size = window.Size { width: 960, height: 600, scale: 1000 }
        resource surface = fire gpu.open(graphics.Surface { title: "X · 光轨", size: size })?
            compensate none
        const adapter = gpu.adapter(surface) else |why| {
            gpu.close(surface)
            return err(why)
        }
        var last = time.to_ns(time.monotonic())
        var queue = graphics.Queue { issued: 0, completed: 0, lost: false }
        var sequence = 0
        var left = false
        var right = false
        var paused = false
        var short_audio = 0
        var history: List[pulse.Input] = []
        var times: List[I64] = []
        var reason = "limit"
        for i in 0..steps {
            const begin = time.to_ns(time.monotonic())
            const event = gpu.next(id: surface, timeout_ms: 16) else |why| {
                gpu.close(surface)
                return err(why)
            }
            match event {
                none => {}
                some(e) => {
                    if e.sequence != sequence + 1 {
                        set reason = "gap"
                        break
                    }
                    set sequence = e.sequence
                    match e.input {
                        closed => {
                            set reason = "closed"
                            break
                        }
                        device_lost => {
                            set reason = "lost"
                            break
                        }
                        minimized => {
                            set paused = true
                            set left = false
                            set right = false
                        }
                        restored(bounds) => {
                            set size = bounds
                            set paused = false
                        }
                        resized(bounds) => {
                            set size = bounds
                        }
                        key(name, down) => {
                            if not paused and name == "ArrowLeft" {
                                set left = down
                            }
                            if not paused and name == "ArrowRight" {
                                set right = down
                            }
                        }
                    }
                }
            }
            var direction = 0
            if left and not right {
                set direction = -1
            }
            if right and not left {
                set direction = 1
            }
            const now = time.to_ns(time.monotonic())
            const input = pulse.Input {
                sequence: w.sequence + 1,
                elapsed_us: (now - last) / 1000,
                direction: direction,
                paused: paused,
            }
            history.push(input)
            set last = now
            const next = pulse.advance(current: w, input: input) else |why| {
                gpu.close(surface)
                return err(why)
            }
            const hit = next.contacts > w.contacts
            set w = next
            if paused {
                continue
            }
            const frame = stage.draw(
                world: w,
                theme: theme,
                size: size,
                number: queue.issued + 1,
            ) else {
                set reason = "invalid"
                break
            }
            if not frame.valid(adapter) {
                set reason = "budget"
                break
            }
            const shown = fire gpu.present(id: surface, frame: frame)
                compensate none
            match shown {
                err(why) => {
                    gpu.close(surface)
                    return err(why)
                }
                ok(_) => {}
            }
            if not queue.submit(frame.number) {
                set reason = "sequence"
                break
            }
            const done = gpu.fence(id: surface, number: frame.number, timeout_ms: 1000) else |why| {
                gpu.close(surface)
                return err(why)
            }
            if not done or not queue.complete(frame.number) {
                set reason = "timeout"
                break
            }
            if hit {
                match device {
                    none => {}
                    some(d) => {
                        const attempt = fire sounds.chime(device: d, pcm: theme.hit)
                            compensate none
                        const played = attempt else |why| {
                            gpu.close(surface)
                            return err(why)
                        }
                        if not played {
                            set short_audio = short_audio + 1
                        }
                    }
                }
            }
            times.push((time.to_ns(time.monotonic()) - begin) / 1000)
        }
        gpu.close(surface)
        return ok(
            Report {
                world: w,
                reason: reason,
                presented: queue.completed,
                short_audio: short_audio,
                frame_us: times,
                inputs: history,
            },
        )
    }
}
