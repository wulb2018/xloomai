use std.io

/// 分段组合小块数据。
strand Scatter @1 {
    /// 将两个字节串的前 8 字节按 2、6 分段。
    /// header: 第一段
    /// body: 第二段
    tool split(header: Bytes, body: Bytes) -> Result[List[Bytes], io.BufferErr] {
        const empty = io.buffer(8)?
        var buf = empty
        buf.write_vectored([header, body])?
        buf.finish()
        const parts = buf.read_vectored([2, 6])?
        return ok(parts.unwrap_or(["".bytes(), "".bytes()]))
    }
}
