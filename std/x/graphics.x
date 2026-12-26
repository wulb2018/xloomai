use std.media
use std.system
use std.window

/// 不要求系统安装图形组件。
pub choice Backend {
    d3d12
    vulkan
    software
}

/// 单次提交预算和硬件能力。
pub record Adapter {
    backend: Backend
    upload_bytes: I64
    max_pixels: I64
    compute: Bool
}

/// 每个表面独占一次调用中的资源。设备丢失后不得沿用。
pub distinct SurfaceId = I64

/// 窗口配置。实际大小可在事件中变化。
pub record Surface {
    title: String
    size: window.Size
}

/// 提供方先处理系统窗口消息，再按序号交给 X。
pub choice Input {
    resized(size: window.Size)
    key(name: String, down: Bool)
    minimized
    restored(size: window.Size)
    device_lost
    closed
}

/// 一次打开内严格连续。
pub record Event {
    sequence: I64
    input: Input
}

/// 归一化设备坐标，深度范围为零到一。颜色使用 RRGGBBAA。
pub record Vertex {
    x: F64
    y: F64
    z: F64
    u: F64
    v: F64
    rgba: I64
}

/// 预装的顶点与片段着色器组合。扩展编号只查找受信部署的着色器。
pub choice Shader {
    color
    textured
    installed(asset: I64)
}

/// 深度写入与透明混合由每个绘制批次选择。
pub record Pipeline {
    shader: Shader
    depth: Bool
    blend: Bool
}

/// 三角形列表。按层与提交顺序绘制。
pub record Draw {
    layer: I64
    pipeline: Pipeline
    first: I64
    count: I64
}

/// 每批顶点和纹理在对应栅栏前保持有效。
pub record Frame {
    number: I64
    size: window.Size
    clear: I64
    vertices: List[Vertex]
    texture: Option[media.Raster]
    draws: List[Draw]
}

/// 实际输出的物理像素和上传预算，单次最多 64 MiB。
pub fn (a: Adapter) fits(size: window.Size) -> Bool {
    if not size.valid() or a.upload_bytes <= 0 or a.upload_bytes > 67108864 or a.max_pixels <= 0 {
        return false
    }
    const width = ((size.width * size.scale) + 999) / 1000
    const height = ((size.height * size.scale) + 999) / 1000
    return width <= a.max_pixels / height
}

fn color_ok(rgba: I64) -> Bool {
    return rgba >= 0 and rgba <= 4294967295
}

fn finite_coordinate(n: F64) -> Bool {
    return n >= -65536.0 and n <= 65536.0
}

/// 编码为五个 F32 和一个四字节颜色。检查范围后才交给提供方转换。
pub fn (f: Frame) valid(adapter: Adapter) -> Bool {
    const n = f.vertices.len()
    if not adapter.fits(f.size) or f.number <= 0 or not color_ok(
        f.clear,
    ) or n > 65536 or n > adapter.upload_bytes / 24 or f.draws.len() > 1024 {
        return false
    }
    match f.texture {
        some(tex) => {
            const budget = media.Budget {
                max_bytes: adapter.upload_bytes - (n * 24),
                max_pixels: 16777216,
                max_pages: 1,
            }
            if not tex.valid(budget) {
                return false
            }
        }
        none => {}
    }
    for p in f.vertices {
        if not finite_coordinate(p.x) or not finite_coordinate(p.y) or not (
            p.z >= 0.0
            and p.z <= 1.0
        ) or not finite_coordinate(p.u) or not finite_coordinate(p.v) or not color_ok(p.rgba) {
            return false
        }
    }
    var layer = 0
    var total = 0
    for d in f.draws {
        if d.layer < layer or d.first < 0 or d.first > n or d.count <= 0 or d.count > n - d.first or d.count % 3 != 0 {
            return false
        }
        set total = total + d.count
        if total > 262144 {
            return false
        }
        set layer = d.layer
        match d.pipeline.shader {
            color => {}
            textured => {
                if f.texture.is_none() {
                    return false
                }
            }
            installed(id) => {
                if id <= 0 {
                    return false
                }
            }
        }
    }
    return true
}

/// 只允许同一次打开内递增的提交和累计完成。
pub record Queue {
    issued: I64
    completed: I64
    lost: Bool
}

/// 允许最多两个在途帧。序号在确认受理后才更新。
pub fn (var q: Queue) submit(number: I64) -> Bool {
    if q.lost or q.completed < 0 or q.issued < q.completed or q.issued == 9223372036854775807 or q.issued - q.completed >= 2 or number != q.issued + 1 {
        return false
    }
    set q.issued = number
    return true
}

/// 栅栏完成后才可复用本批资源。
pub fn (var q: Queue) complete(number: I64) -> Bool {
    if q.lost or q.completed < 0 or number <= q.completed or number > q.issued {
        return false
    }
    set q.completed = number
    return true
}

/// 表面缺失时报告结构化错误。关闭后提供方负责排空在途资源。
pub interface Graphics @1 resource {
    fn open(request: Surface) -> Result[SurfaceId, system.SystemErr] uses fire
    fn adapter(id: SurfaceId) -> Result[Adapter, system.SystemErr]
    fn next(id: SurfaceId, timeout_ms: I64) -> Result[Option[Event], system.SystemErr]
    fn present(id: SurfaceId, frame: Frame) -> Result[Unit, system.SystemErr] uses fire
    fn fence(id: SurfaceId, number: I64, timeout_ms: I64) -> Result[Bool, system.SystemErr]
    fn close(id: SurfaceId)
}

/// 定长有界的整数计算。输出单元与输入一一对应。
pub choice Kernel {
    square
    installed(asset: I64)
}

/// 计算不依赖窗口。提交与回读只返回普通数据。
pub interface Compute @1 {
    fn probe() -> Result[Option[Adapter], system.SystemErr]
    fn dispatch(
        kernel: Kernel,
        values: List[I64],
        timeout_ms: I64,
    ) -> Result[List[I64], system.SystemErr] uses fire
}

/// 计算缓冲使用有符号 32 位整数，内置平方只接受结果可精确表示的输入。
pub fn (k: Kernel) accepts(values: List[I64], adapter: Adapter) -> Bool {
    if not adapter.compute or adapter.upload_bytes <= 0 or adapter.upload_bytes > 67108864 or values.is_empty() or values.len() > 65536 or values.len() > adapter.upload_bytes / 4 {
        return false
    }
    return match k {
        square => values.all(|n| n >= -46340 and n <= 46340)
        installed(id) => id > 0 and values.all(|n| n >= -2147483648 and n <= 2147483647)
    }
}
