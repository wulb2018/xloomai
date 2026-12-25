// 从十六进制输入中取一段二进制数据。负的起点从末尾倒数。
use std.encode
use std.io

/// 查看字节，不把任意二进制数据当作 UTF-8 文本。
strand ByteReader @1 {
    /// 读一段，返回小写十六进制。
    /// hex: 每字节两位十六进制
    /// offset: 从 0 开始的位置，负数相对末尾
    /// count: 要读的字节数
    /// exact: 是否必须读满
    tool extract(hex: String, offset: I64, count: I64, exact: Bool) -> Result[String, String] {
        const data = encode.from_hex(hex) else {
            return err("十六进制输入无效")
        }
        var reader = io.cursor(data)
        const origin = match offset < 0 {
            true => io.SeekFrom.end(offset)
            false => io.SeekFrom.start(offset)
        }
        if reader.seek(origin).is_err() {
            return err("位置无效")
        }
        const part = match exact {
            true => reader.read_exact(count)
            false => reader.read(count)
        }
        return match part {
            ok(bytes) => ok(encode.hex(bytes))
            err(reason) => err("\{reason}")
        }
    }
}
