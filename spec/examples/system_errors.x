// 协议规定前四个字节是标记，后面到换行是标题。标记允许包含任意字节。
use std.encode
use std.io
use std.system

/// 已解析的标记和标题。
pub record Header {
    tag: String
    title: String
}

/// 用一致的错误结构指出读标记还是读标题失败。
strand PacketReader @1 {
    /// 读取一条报文的头部，标题允许在数据末尾结束。
    /// data: 报文开头最多 4100 字节
    tool header(data: Bytes len 0..=4100) -> Result[Header, system.SystemErr] {
        var cursor = io.cursor(data)
        const tag = cursor.read_exact(4) else |error| {
            return err(system.from_cursor(operation: "header.tag", error: error))
        }
        const remaining = cursor.read(data.len()) else |error| {
            return err(system.from_cursor(operation: "header.body", error: error))
        }
        const empty = io.buffer(data.len()) else |error| {
            return err(system.from_buffer(operation: "header.buffer", error: error))
        }
        var input = empty
        match input.write_all(remaining) {
            ok(_) => {}
            err(error) => {
                return err(system.from_buffer(operation: "header.body", error: error))
            }
        }
        input.finish()
        const title = input.read_line() else |error| {
            return err(system.from_buffer(operation: "header.title", error: error))
        }
        return ok(Header { tag: encode.hex(tag), title: title.unwrap_or("") })
    }
}
