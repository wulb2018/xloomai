use std.text

/// 从一段字节读取一帧。next 是剩余数据的起点。
pub record Frame {
    payload: Bytes
    next: I64
}

/// 截断可等后续数据，非法格式和超预算必须拒绝。
pub choice Problem {
    truncated
    invalid
    limit_exceeded
}

/// Netstring 长度以字节计。硬上限 1 MiB。
pub fn encode(data: Bytes) -> Result[Bytes, Problem] {
    if data.len() > 1048576 {
        return err(Problem.limit_exceeded)
    }
    const size = data.len()
    return ok(Bytes.join(["\{size}:".bytes(), data, ",".bytes()]))
}

/// 无状态解析，失败不消费任何输入。
pub fn read(data: Bytes, start: I64, limit: I64) -> Result[Frame, Problem] {
    if start < 0 or start > data.len() or limit < 0 or limit > 1048576 {
        return err(Problem.invalid)
    }
    var i = start
    while i < data.len() and data.get(i) != some(58) {
        const b = data.get(i).unwrap_or(0)
        if b < 48 or b > 57 or (i > start and data.get(start) == some(48)) {
            return err(Problem.invalid)
        }
        if i - start == 7 {
            return err(Problem.limit_exceeded)
        }
        set i = i + 1
    }
    if i == data.len() {
        return err(Problem.truncated)
    }
    const digits = text.decode_lossy(data.slice(start: start, end: i))
    const n = text.parse_int(digits).unwrap_or(-1)
    if n < 0 {
        return err(Problem.invalid)
    }
    if n > limit {
        return err(Problem.limit_exceeded)
    }
    const begin = i + 1
    if data.len() - begin <= n {
        return err(Problem.truncated)
    }
    if data.get(begin + n) != some(44) {
        return err(Problem.invalid)
    }
    return ok(Frame { payload: data.slice(start: begin, end: begin + n), next: begin + n + 1 })
}
