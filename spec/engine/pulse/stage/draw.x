use pulse
use std.graphics
use std.window
use std.system
use std.voice

/// 场景配色与撞击音效。每个值带有独立的资源版本。
pub record Theme {
    generation: I64
    primary: I64
    accent: I64
    hit: Bytes
}

/// 加载两种 RRGGBBAA 颜色与一段 16 kHz 单声道 PCM。
pub fn load(generation: I64, colors: List[I64], hit: Bytes) -> Option[Theme] {
    if generation < 1 or colors.len() != 2 or hit.len() < 2 or hit.len() > 32000 or hit.len() % 2 != 0 {
        return none
    }
    for c in colors {
        if c < 0 or c > 4294967295 or c % 256 != 255 {
            return none
        }
    }
    return some(Theme { generation: generation, primary: colors[0], accent: colors[1], hit: hit })
}

/// 两个错开的三角波叠加，40 ms 后衰减到零。
pub fn tone() -> Bytes {
    var out: List[U8] = []
    for i in 0..640 {
        var signal = 0
        for period in [24, 32] {
            var phase = i % period
            if phase * 2 >= period {
                set phase = period - phase
            }
            set signal = signal + ((phase * 12000) / period) - 3000
        }
        var sample = (signal * (639 - i)) / 639
        if sample < 0 {
            set sample = sample + 65536
        }
        out.push(narrow[U8](sample % 256).unwrap_or(0))
        out.push(narrow[U8](sample / 256).unwrap_or(0))
    }
    return Bytes.of(out)
}

record Canvas {
    vertices: List[graphics.Vertex]
}

fn (var c: Canvas) quad(x: I64, y: I64, width: I64, height: I64, skew: I64, left: I64, right: I64) {
    for n in [0, 1, 2, 0, 2, 3] {
        var px = x
        var py = y
        var tint = left
        if n == 1 or n == 2 {
            set px = px + width
            set tint = right
        }
        if n >= 2 {
            set py = py + height
            set px = px + skew
        }
        const u = narrow[F64](px).unwrap_or(0.0) / 480.0
        const v = narrow[F64](py).unwrap_or(0.0) / 300.0
        c.vertices.push(
            graphics.Vertex { x: u - 1.0, y: 1.0 - v, z: 0.0, u: 0.0, v: 0.0, rgba: tint },
        )
    }
}

/// 一帧一次上传。场地采用固定的逻辑坐标，窗口仅决定输出像素数。
pub fn draw(
    world: pulse.World,
    theme: Theme,
    size: window.Size,
    number: I64,
) -> Option[graphics.Frame] {
    if not world.valid_state() or not size.valid() or number < 1 {
        return none
    }
    var c = Canvas { vertices: [] }
    const a = theme.primary
    const b = theme.accent
    const grid = 388051967
    for i in 0..11 {
        c.quad(x: i * 96, y: 0, width: 1, height: 600, skew: 0, left: grid, right: grid)
    }
    for j in 1..10 {
        c.quad(x: 0, y: j * 60, width: 960, height: 1, skew: 0, left: grid, right: grid)
    }
    for bar in 0..12 {
        var tint = grid
        if bar < world.contacts % 13 {
            set tint = a
        }
        c.quad(x: 28 + (bar * 22), y: 24, width: 15, height: 6, skew: -3, left: tint, right: tint)
    }
    for ball in world.balls {
        for t in [3, 2, 1, 0] {
            const r = 11 - (t * 3)
            const px = ball.x - (ball.dx * t * 2)
            const py = ball.y - (ball.dy * t * 2)
            var tint = b
            if t == 0 {
                set tint = a
            }
            c.quad(
                x: px - 2,
                y: py - r,
                width: r + 2,
                height: r * 2,
                skew: -r,
                left: tint,
                right: b,
            )
        }
    }
    const h = world.flash
    c.quad(x: world.paddle - 90, y: 540, width: 180, height: 10 + h, skew: -5, left: a, right: b)
    if h > 0 {
        c.quad(
            x: world.paddle - 90,
            y: 540,
            width: 180,
            height: 2,
            skew: 0,
            left: 4294967295,
            right: a,
        )
    }
    const pipeline = graphics.Pipeline { shader: graphics.Shader.color, depth: false, blend: false }
    const draw_call = graphics.Draw {
        layer: 0,
        pipeline: pipeline,
        first: 0,
        count: c.vertices.len(),
    }
    return some(
        graphics.Frame {
            number: number,
            size: size,
            clear: 118232831,
            vertices: c.vertices,
            texture: none,
            draws: [draw_call],
        },
    )
}

/// 播放一段碰撞声。由应用选择输出，不允许录音。
pub interface Sounds @1 {
    fn chime(device: voice.Device, pcm: Bytes) -> Result[Bool, system.SystemErr] uses fire
}
