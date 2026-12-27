use std.media
use std.process

/// 独立的单页阅读器。只在本机为受信调用者绑定 x-document。
strand Reader @1 {
    need decoder: process.Program@1

    /// 从调用者已核准的本机文档读一页。
    /// path: PDF 的完整路径
    /// number: 页码从 1 开始
    /// picture: 需要页面图时为 true
    tool read_page(
        path: String,
        number: I64,
        picture: Bool,
    ) -> Result[media.PdfResult, String] uses fire {
        const request = media.PdfRequest {
            path: path,
            picture: picture,
            first: number,
            last: number,
        }
        const command = request.command()?
        const done = fire decoder.run(command)
            compensate none
        const output = done else |why| {
            return err("未完成读取。\{why}")
        }
        return request.read_output(output)
    }
}
