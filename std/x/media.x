use std.system
use std.window

/// 按请求限制解码内存、页数和几何尺寸。
pub record Budget {
    max_bytes: I64
    max_pixels: I64
    max_pages: I64
}

/// 像素大小，宽高单位为物理像素。
pub record Extent {
    width: I64
    height: I64
}

/// 每行连续 RGBA8，行尾可填零。
pub record Raster {
    size: Extent
    stride: I64
    data: Bytes
}

/// 编解码格式。
pub choice Codec {
    png
    jpeg
}

/// 预览数据不携带可执行脚本或外部导航。
pub choice PageView {
    image(value: Raster)
    page(number: I64, total: I64, value: Raster)
}

/// 字体、方向和语言用于塑形及换行。
pub record Style {
    family: String
    language: String
    right_to_left: Bool
    size_milli: I64
}

/// 起止位置是 Unicode 标量区间，允许同簇多个字形。
pub record Glyph {
    face: Bytes
    index: I64
    start: I64
    end: I64
    x_milli: I64
    y_milli: I64
}

/// 分行后的字形顺序由排版提供方决定。
pub record Layout {
    size: Extent
    glyphs: List[Glyph]
}

/// 桌面捕获必须使用独立的门户或系统同意，不得由应用窗口权限推导。
pub choice Target {
    own(id: window.WindowId)
    desktop(display: Bytes)
}

/// 每次捕获的来源与同意代。
pub record Consent {
    target: Target
    generation: I64
    operation: I64
}

/// 捕获结果与原始同意绑定。
pub record Shot {
    consent: Consent
    image: Raster
}

/// 输入与输出上限。乘法之前先按除法核对。
pub fn (b: Budget) valid() -> Bool {
    return b.max_bytes > 0 and b.max_bytes <= 67108864 and b.max_pixels > 0 and b.max_pixels <= 16777216 and b.max_pages > 0 and b.max_pages <= 10000
}

/// 在分配之前检查最小像素占用。
pub fn (b: Budget) fits(size: Extent) -> Bool {
    if not b.valid() or size.width <= 0 or size.height <= 0 {
        return false
    }
    return size.width <= b.max_pixels / size.height and size.width <= (
        b.max_bytes
        / 4
    ) / size.height
}

/// 验证行距与实际长度。
pub fn (r: Raster) valid(budget: Budget) -> Bool {
    if not budget.fits(r.size) or r.stride < (r.size.width * 4) {
        return false
    }
    if r.stride > budget.max_bytes / r.size.height {
        return false
    }
    return r.data.len() == (r.stride * r.size.height)
}

/// 只接受与本次请求一致的合法结果，不允许桌面图像替代窗口图像。
pub fn (shot: Shot) accepts(request: Consent, budget: Budget) -> Bool {
    if request.operation <= 0 or request.generation <= 0 or shot.consent != request {
        return false
    }
    match request.target {
        own(id) => {
            if id.value <= 0 {
                return false
            }
        }
        desktop(display) => {
            if display.len() == 0 {
                return false
            }
        }
    }
    return shot.image.valid(budget)
}

/// 验证单页编号与实际总数，图像不接受页码。
pub fn (preview: PageView) valid(number: Option[I64], budget: Budget) -> Bool {
    return match preview {
        image(value) => number.is_none() and value.valid(budget)
        page(n, total, value) => number == some(
            n,
        ) and n > 0 and n <= total and total <= budget.max_pages and value.valid(
            budget,
        )
    }
}

/// 核实字形属于正文区间。视觉顺序不要求单调，允许连字与双向文本。
pub fn (layout: Layout) valid(value: String, budget: Budget) -> Bool {
    if not budget.fits(
        layout.size,
    ) or value.bytes().len() > budget.max_bytes or layout.glyphs.len() > budget.max_bytes / 48 {
        return false
    }
    const count = value.chars().len()
    for glyph in layout.glyphs {
        if glyph.start < 0 or glyph.end <= glyph.start or glyph.end > count or glyph.index < 0 or glyph.face.len() == 0 {
            return false
        }
    }
    return true
}

/// 只读内容处理不得自动联网。
pub interface Media @1 {
    fn decode(data: Bytes, codec: Codec, budget: Budget) -> Result[Raster, system.SystemErr]
    fn encode(image: Raster, codec: Codec, budget: Budget) -> Result[Bytes, system.SystemErr]
    fn pdf(data: Bytes, number: I64, budget: Budget) -> Result[PageView, system.SystemErr]
    fn layout(
        value: String,
        style: Style,
        width: I64,
        budget: Budget,
    ) -> Result[Layout, system.SystemErr]
    fn render(layout: Layout, budget: Budget) -> Result[Raster, system.SystemErr]
}

/// 截图和打印须明确授权。提交后取消不能保证物理打印未发生。
pub interface Output @1 {
    fn capture(request: Consent, budget: Budget) -> Result[Shot, system.SystemErr] uses fire
    fn print_page(operation: I64, preview: PageView) -> Result[Unit, system.SystemErr] uses fire
}
