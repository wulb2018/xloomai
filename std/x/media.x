use std.encode
use std.json
use std.process
use std.text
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

/// 通过已获准的独立进程读取 PDF。路径和页码都由调用者选定。
pub record PdfRequest {
    path: String
    picture: Bool
    first: I64
    last: I64
}

/// 文字和 PNG 两者只返回一种。first 从 1 开始，count 是原文档总页数。
pub record PdfResult {
    first: I64
    count: I64
    pages: List[String]
    images: List[Bytes]
}

fn (request: PdfRequest) check_range() -> Result[Unit, String] {
    if request.first < 1 or request.last < request.first or request.last > 1000000 or (
        request.picture
        and request.last - request.first >= 5
    ) {
        return err("invalid page numbers; at most 5 pages of images at a time")
    }
    return ok(())
}

/// 构造给 x-document 的一次请求。只有受信方能选择程序和准许读取的路径。
pub fn (request: PdfRequest) command() -> Result[process.Call, String] {
    request.check_range()?
    if request.path.contains("\u{0}") or not request.path.lower().ends_with(".pdf") {
        return err("invalid PDF path")
    }
    var job = process.Call.of(["--pdf-decode"])
    set job.input = json.encode(request).bytes()
    if job.input.len() > 65536 {
        return err("the PDF request is too long")
    }
    set job.limit = 30s
    return ok(job)
}

/// 用原请求核对解码子进程的退出状态、输出和页码。
pub fn (request: PdfRequest) read_output(output: process.Output) -> Result[PdfResult, String] {
    if not output.is_ok() or output.is_cut or output.out.len() > 1048576 {
        return err("the process that decodes documents failed, or its output is incomplete")
    }
    const raw = text.decode(output.out) else {
        return err("the reply of the document decoder is invalid")
    }
    return request.read_reply(raw)
}

/// 对已由进程提供方核对退出状态的 JSON 回复做同样的检查。
pub fn (request: PdfRequest) read_reply(data: String) -> Result[PdfResult, String] {
    request.check_range()?
    if data.bytes().len() > 1048576 {
        return err("the reply of the document decoder is too long")
    }
    const packet = json.parse(data) else {
        return err("the reply of the document decoder is invalid")
    }
    if json.get[json.Value](value: packet, path: "$.error").is_ok() {
        const why = json.get[String](value: packet, path: "$.error").unwrap_or("")
        if not why.is_empty() {
            return err(why)
        }
        return err("the reply of the document decoder is invalid")
    }
    const has_pages = json.get[json.Value](value: packet, path: "$.pages").is_ok()
    const has_images = json.get[json.Value](value: packet, path: "$.images").is_ok()
    if has_pages == has_images or has_images != request.picture {
        return err("the PDF reply has another content type")
    }
    const count = json.get[I64](value: packet, path: "$.count").unwrap_or(0)
    const first = json.get[I64](value: packet, path: "$.first").unwrap_or(0)
    if count < request.first or first != request.first {
        return err("the PDF page numbers differ from the request")
    }
    var end = request.last
    if count < end {
        set end = count
    }
    const expected = end - first + 1
    if request.picture {
        const pictures = json.get[List[String]](value: packet, path: "$.images") else {
            return err("the PDF page images are missing")
        }
        if pictures.len() != expected {
            return err("the number of PDF page images is wrong")
        }
        var total = 0
        var images: List[Bytes] = []
        for png in pictures {
            const raw = encode.from_base64(png) else {
                return err("a PDF page image is malformed")
            }
            if raw.len() < 12 or encode.hex(raw.slice(start: 0, end: 8)) != "89504e470d0a1a0a" {
                return err("a PDF page image is malformed")
            }
            set total = total + raw.len()
            if total > 600000 {
                return err("the images are too large; ask for fewer pages")
            }
            images.push(raw)
        }
        return ok(PdfResult { first: first, count: count, pages: [], images: images })
    }
    const pages = json.get[List[String]](value: packet, path: "$.pages") else {
        return err("the text of the PDF pages is missing")
    }
    if pages.is_empty() or pages.len() > expected {
        return err("the number of PDF page texts is wrong")
    }
    var chars = 0
    for page in pages {
        set chars = chars + page.chars().len()
    }
    if chars > 30000 or (pages.len() < expected and chars < 30000) {
        return err("the text of the PDF pages is too long or incomplete")
    }
    return ok(PdfResult { first: first, count: count, pages: pages, images: [] })
}
