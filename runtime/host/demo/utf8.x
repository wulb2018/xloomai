use std.text

/// 读取通过工具通道收到的 Base64 正文。
strand Reader @1 {
    weave {}

    /// 正文是合法 UTF-8 时返回文本。
    /// body: 原始字节
    tool decode(body: Bytes) -> Option[String] {
        return text.decode(body)
    }

    /// 预览可能包含无效字节的正文。
    /// body: 原始字节
    tool preview_text(body: Bytes) -> String {
        return text.decode_lossy(body)
    }
}
