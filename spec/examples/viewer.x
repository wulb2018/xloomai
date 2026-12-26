use std.media
use std.system

/// 只读单页预览。没有桌面捕获、联网或打印权限。
strand Viewer @1 {
    need documents: media.Media@1

    /// 校验申请与交付的页号及内存上限。
    /// data: 调用方已获准读取的 PDF
    /// number: 从一开始的页码
    tool page(data: Bytes, number: I64) -> Result[Option[media.PageView], system.SystemErr] {
        const budget = media.Budget { max_bytes: 16777216, max_pixels: 4194304, max_pages: 500 }
        if data.is_empty() or data.len() > budget.max_bytes or number <= 0 or number > budget.max_pages {
            return ok(none)
        }
        const result = documents.pdf(data: data, number: number, budget: budget)?
        if not result.valid(number: some(number), budget: budget) {
            return ok(none)
        }
        return ok(some(result))
    }
}
