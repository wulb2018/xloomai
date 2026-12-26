use std.graphics
use std.media
use std.math
use std.window
use std.system

record Point {
    x: F64
    y: F64
    z: F64
}

fn project(p: Point, yaw: F64, aspect: F64, tint: I64) -> graphics.Vertex {
    const horizontal = (p.x * math.cos(yaw)) - (p.z * math.sin(yaw))
    const depth = 4.0 + (p.x * math.sin(yaw)) + (p.z * math.cos(yaw))
    const x = (horizontal * 2.3) / (aspect * depth)
    const y = (p.y * 2.3) / depth
    return graphics.Vertex { x: x, y: y, z: 1.0 - (1.0 / depth), u: 0.0, v: 0.0, rgba: tint }
}

fn mark(x: F64, y: F64, u: F64, v: F64) -> graphics.Vertex {
    return graphics.Vertex { x: x, y: y, z: 0.0, u: u, v: v, rgba: 4294967295 }
}

fn scene(number: I64, size: window.Size, yaw: F64) -> graphics.Frame {
    const aspect = narrow[F64](size.width).unwrap_or(1.0) / narrow[F64](size.height).unwrap_or(1.0)
    var points: List[graphics.Vertex] = []
    // 两组经纬带。斜向上的两条带反向起伏，四处交点的遮挡交替变化。
    for rising in [true, false] {
        for side in [-0.15, 0.15] {
            var slope = 1.0
            var left = 1414594559
            var right = 1508442111
            if not rising {
                set slope = -1.0
                set left = 1122950143
                set right = 2004418559
            }
            if side < 0.0 {
                if rising {
                    set left = 692051199
                    set right = 715325439
                } else {
                    set left = 680263679
                    set right = 1615200255
                }
            }
            const steps = [-1.0, -0.27, 0.0, 0.27, 1.0]
            for section in 0..4 {
                for corner in [0, 1, 2, 0, 2, 3] {
                    var index = section
                    if corner == 1 or corner == 2 {
                        set index = section + 1
                    }
                    var edge = side - 0.108
                    if corner >= 2 {
                        set edge = side + 0.108
                    }
                    const along = steps[index]
                    var z = 0.0
                    if rising {
                        set z = math.clamp(x: along * 0.32, lo: -0.08, hi: 0.08)
                        if side < 0.0 {
                            set z = -z
                        }
                    }
                    const p = Point { x: along - (slope * edge), y: (slope * along) + edge, z: z }
                    const t = (along + 1.0) * 0.5
                    var tint = 0
                    for unit in [16777216, 65536, 256] {
                        const channel = mix(
                            a: left,
                            b: right,
                            c: right,
                            s: t,
                            t: 0.0,
                            divisor: unit,
                        )
                        set tint = (tint * 256) + channel
                    }
                    points.push(project(p: p, yaw: yaw, aspect: aspect, tint: (tint * 256) + 255))
                }
            }
        }
    }
    // 下方的渐变条使用屏幕坐标，不随相机移动。
    const ticks = [
        mark(x: -0.32, y: -0.88, u: 0.0, v: 1.0),
        mark(x: 0.32, y: -0.88, u: 1.0, v: 1.0),
        mark(x: 0.32, y: -0.86, u: 1.0, v: 0.0),
        mark(x: -0.32, y: -0.86, u: 0.0, v: 0.0),
    ]
    for i in [0, 1, 2, 0, 2, 3] {
        points.push(ticks[i])
    }
    const tex = media.Raster {
        size: media.Extent { width: 2, height: 1 },
        stride: 8,
        data: Bytes.of([48, 100, 255, 224, 24, 220, 234, 224]),
    }
    const mesh = graphics.Pipeline { shader: graphics.Shader.color, depth: true, blend: false }
    const overlay = graphics.Pipeline {
        shader: graphics.Shader.textured,
        depth: false,
        blend: true,
    }
    return graphics.Frame {
        number: number,
        size: size,
        clear: 135011327,
        vertices: points,
        texture: some(tex),
        draws: [
            graphics.Draw { layer: 0, pipeline: mesh, first: 0, count: 96 },
            graphics.Draw { layer: 1, pipeline: overlay, first: 96, count: 6 },
        ],
    }
}

/// 按左右方向键绕交叉处移动相机。每次调用只拥有一个表面。
strand Orbit @1 {
    need gpu: graphics.Graphics@1

    /// 运行有界的绘制循环，关闭或失去设备时不自动再开。
    /// steps: 本次最多轮询次数
    tool run(steps: I64 in 1..=3600) -> Result[String, system.SystemErr] uses fire {
        var size = window.Size { width: 960, height: 600, scale: 1000 }
        resource surface = fire gpu.open(graphics.Surface { title: "X · 经纬", size: size })?
            compensate none
        const info = gpu.adapter(surface) else |why| {
            gpu.close(surface)
            return err(why)
        }
        var yaw = 0.0
        var minimized = false
        var sequence = 0
        var queue = graphics.Queue { issued: 0, completed: 0, lost: false }
        for step in 0..steps {
            var delay = 16
            if step == 0 {
                set delay = 0
            }
            const input = gpu.next(id: surface, timeout_ms: delay) else |why| {
                gpu.close(surface)
                return err(why)
            }
            match input {
                some(event) => {
                    if event.sequence != sequence + 1 {
                        gpu.close(surface)
                        return ok("事件缺失")
                    }
                    set sequence = event.sequence
                    match event.input {
                        closed => {
                            gpu.close(surface)
                            return ok("已关闭")
                        }
                        device_lost => {
                            set queue.lost = true
                            gpu.close(surface)
                            return ok("设备丢失")
                        }
                        minimized => {
                            set minimized = true
                        }
                        resized(bounds) => {
                            set size = bounds
                        }
                        restored(bounds) => {
                            set size = bounds
                            set minimized = false
                        }
                        key(name, down) => {
                            if down and name == "ArrowLeft" {
                                set yaw = yaw - 0.12
                            }
                            if down and name == "ArrowRight" {
                                set yaw = yaw + 0.12
                            }
                        }
                    }
                }
                none => {}
            }
            if minimized {
                continue
            }
            const frame = scene(number: queue.issued + 1, size: size, yaw: yaw)
            if not frame.valid(info) {
                gpu.close(surface)
                return ok("超出图形预算")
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
                gpu.close(surface)
                return ok("提交号不一致")
            }
            const done = gpu.fence(id: surface, number: frame.number, timeout_ms: 1000) else |why| {
                gpu.close(surface)
                return err(why)
            }
            if not done or not queue.complete(frame.number) {
                gpu.close(surface)
                return ok("等待帧完成超时")
            }
        }
        gpu.close(surface)
        return ok("已呈现 \{queue.completed} 帧")
    }
}

/// 独立的无窗口计算。
strand Squares @1 {
    need compute: graphics.Compute@1

    /// 返回探测、调度和回读检查是否全部成功。
    tool verify() -> Result[Bool, system.SystemErr] uses fire {
        const info = compute.probe()? else {
            return ok(false)
        }
        const kernel = graphics.Kernel.square
        const values = [-3, 0, 7, 1024]
        if not kernel.accepts(values: values, adapter: info) {
            return ok(false)
        }
        const result = fire compute.dispatch(kernel: kernel, values: values, timeout_ms: 1000)?
            compensate none
        return ok(result == [9, 0, 49, 1048576])
    }
}

// 离线对照只处理本例的两种管线。每像素在中心取样，按深度选择彩带，再混合屏幕图层。
fn component(rgba: I64, divisor: I64) -> F64 {
    return narrow[F64]((rgba / divisor) % 256).unwrap_or(0.0)
}

fn mix(a: I64, b: I64, c: I64, s: F64, t: F64, divisor: I64) -> I64 {
    const x = component(rgba: a, divisor: divisor) * (1.0 - s - t)
    const y = component(rgba: b, divisor: divisor) * s
    const z = component(rgba: c, divisor: divisor) * t
    return round[I64](x + y + z).unwrap_or(0)
}

fn pixel(frame: graphics.Frame, x: F64, y: F64) -> I64 {
    var color = frame.clear
    var depth = 1.0
    for draw in frame.draws {
        for triangle in 0..(draw.count / 3) {
            const i = draw.first + (triangle * 3)
            const a = frame.vertices[i]
            const b = frame.vertices[i + 1]
            const c = frame.vertices[i + 2]
            const det = ((b.x - a.x) * (c.y - a.y)) - ((c.x - a.x) * (b.y - a.y))
            if det == 0.0 {
                continue
            }
            const s = (((x - a.x) * (c.y - a.y)) - ((y - a.y) * (c.x - a.x))) / det
            const t = (((y - a.y) * (b.x - a.x)) - ((x - a.x) * (b.y - a.y))) / det
            if s < 0.0 or t < 0.0 or s + t > 1.0 {
                continue
            }
            const z = (a.z * (1.0 - s - t)) + (b.z * s) + (c.z * t)
            if draw.pipeline.depth and z >= depth {
                continue
            }
            if draw.pipeline.depth {
                set depth = z
            }
            var rgb = 0
            if draw.pipeline.shader == graphics.Shader.textured {
                const tex = frame.texture else {
                    return color
                }
                const u = (a.u * (1.0 - s - t)) + (b.u * s) + (c.u * t)
                var offset = 0
                if u >= 0.5 {
                    set offset = 4
                }
                const alpha: I64 = widen(tex.data.list()[offset + 3])
                for channel in 0..3 {
                    const fg: I64 = widen(tex.data.list()[offset + channel])
                    const unit = [16777216, 65536, 256][channel]
                    const bg = (color / unit) % 256
                    set rgb = (rgb * 256) + (((fg * alpha) + (bg * (255 - alpha)) + 127) / 255)
                }
            } else {
                for divisor in [16777216, 65536, 256] {
                    const byte = mix(a: a.rgba, b: b.rgba, c: c.rgba, s: s, t: t, divisor: divisor)
                    set rgb = (rgb * 256) + byte
                }
            }
            set color = (rgb * 256) + 255
            break
        }
    }
    return color
}

/// 不加载桌面和 GPU 的离线对照图。
strand Reference @1 {
    /// 输出 256 × 160 的 RGBA8。每格转动 0.12 弧度。
    /// turn: 从中央视角向左右移动的格数
    tool preview(turn: I64 in -12..=12) -> Bytes {
        const size = window.Size { width: 256, height: 160, scale: 1000 }
        const frame = scene(number: 1, size: size, yaw: narrow[F64](turn).unwrap_or(0.0) * 0.12)
        var data: List[U8] = []
        for row in 0..160 {
            const y = 1.0 - ((narrow[F64](row).unwrap_or(0.0) + 0.5) / 80.0)
            for col in 0..256 {
                const x = ((narrow[F64](col).unwrap_or(0.0) + 0.5) / 128.0) - 1.0
                const color = pixel(frame: frame, x: x, y: y)
                for unit in [16777216, 65536, 256, 1] {
                    data.push(narrow[U8]((color / unit) % 256).unwrap_or(0))
                }
            }
        }
        return Bytes.of(data)
    }
}
