// 从任意位置分块的字节流中还原文本行。用十六进制表示各块，便于传入半个 UTF-8 字符。
use std.encode
use std.io
use std.text

/// 一个小型二进制报文，类型和正文用十六进制显示。
pub record Packet {
    kind: String
    topic: String
    body: String
}

/// 分块文本的读取工具。
strand ByteStream @1 {
    /// 拆分 UTF-8 文本，去掉 LF 或 CRLF。
    /// chunks: 依次到达的十六进制数据块
    /// capacity: 每行最多占用的字节数，换行符也算
    tool lines(chunks: List[String], capacity: I64) -> Result[List[String], String] {
        const empty = io.buffer(capacity) else {
            return err("容量必须为正")
        }
        var input = empty
        var out: List[String] = []
        for chunk in chunks {
            const data = encode.from_hex(chunk) else {
                return err("十六进制输入无效")
            }
            var start: I64 = 0
            while start < data.len() {
                const part = data.slice(start: start, end: data.len())
                const n = input.write(part) else {
                    return err("一行超过了容量")
                }
                set start = start + n
                while input.size > 0 {
                    const line = input.read_line() else |e| {
                        // 恰好填满且没有 LF 时，可能已是最后一行。下一块到达或结束后才能判断。
                        if e == io.BufferErr.would_block or e == io.BufferErr.too_large {
                            break
                        }
                        return err("\{e}")
                    }
                    out.push(line.unwrap_or(""))
                }
            }
        }
        input.finish()
        const last = input.read_line() else |e| {
            return err("\{e}")
        }
        match last {
            some(s) => out.push(s)
            none => {}
        }
        return ok(out)
    }

    /// 读两字节类型、以零字节结束的 UTF-8 主题和剩余正文，报文上限为 64 KiB。
    /// chunks: 依次到达的十六进制数据块
    tool packet(chunks: List[String]) -> Result[Packet, String] {
        const empty = io.buffer(65536) else {
            return err("容量无效")
        }
        var input = empty
        for chunk in chunks {
            const part = encode.from_hex(chunk) else {
                return err("十六进制输入无效")
            }
            if input.write_all(part).is_err() {
                return err("报文过长")
            }
        }
        input.finish()
        const kind = input.read_exact(2) else {
            return err("缺少报文类型")
        }
        const field = input.read_until(0) else |e| {
            return err("\{e}")
        }
        const name = field else {
            return err("缺少主题")
        }
        if name.get(name.len() - 1) != some(0) {
            return err("缺少主题结束符")
        }
        const topic = text.decode(name.slice(start: 0, end: name.len() - 1)) else {
            return err("主题不是 UTF-8")
        }
        const body = input.read(65536) else |e| {
            return err("\{e}")
        }
        return ok(Packet {
            kind: encode.hex(kind),
            topic: topic,
            body: encode.hex(body.unwrap_or("".bytes())),
        })
    }
}
