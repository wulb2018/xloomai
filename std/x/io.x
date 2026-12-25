// std.io 的内存读取部分。只处理已有的 Bytes，不打开文件或连接。

const max_position: I64 = 9_223_372_036_854_775_807

/// 一段只读字节和下一次读的位置。用 cursor 创建，位置从 0 开始。
pub record Cursor {
    data: Bytes
    position: I64
}

/// 从开头定位，或从当前位置、末尾按有符号偏移量移动。
pub choice SeekFrom {
    start(position: I64)
    current(offset: I64)
    end(offset: I64)
}

/// 读取和定位错误。操作失败时游标不移动。
pub choice IoErr {
    invalid_length
    invalid_position
    unexpected_eof(needed: I64, available: I64)
}

/// 从头读取一段内存中的字节。
pub fn cursor(data: Bytes) -> Cursor {
    return Cursor { data: data, position: 0 }
}

/// 定位并返回新位置。允许超过末尾，不能是负数或超过 I64。
pub fn (var c: Cursor) seek(origin: SeekFrom) -> Result[I64, IoErr] {
    const next = match origin {
        start(pos) => shifted(base: 0, offset: pos)
        current(delta) => shifted(base: c.position, offset: delta)
        end(delta) => shifted(base: c.data.len(), offset: delta)
    }
    set c.position = next?
    return ok(c.position)
}

// 先比较再相加。offset 可能是最小的 I64，不能对它取负。
fn shifted(base: I64, offset: I64) -> Result[I64, IoErr] {
    if base < 0 {
        return err(IoErr.invalid_position)
    }
    if offset < -base or offset > max_position - base {
        return err(IoErr.invalid_position)
    }
    return ok(base + offset)
}

/// 最多读 len 个字节。读到末尾或 len 为 0 时返回空字节。
pub fn (var c: Cursor) read(len: I64) -> Result[Bytes, IoErr] {
    return c.take_bytes(len: len, exact: false)
}

/// 读满 len 个字节。剩余不足时报告所需数和剩余数，保留原位置。
pub fn (var c: Cursor) read_exact(len: I64) -> Result[Bytes, IoErr] {
    return c.take_bytes(len: len, exact: true)
}

fn (var c: Cursor) take_bytes(len: I64, exact: Bool) -> Result[Bytes, IoErr] {
    if len < 0 {
        return err(IoErr.invalid_length)
    }
    if c.position < 0 {
        return err(IoErr.invalid_position)
    }
    const available = match c.position < c.data.len() {
        true => c.data.len() - c.position
        false => 0
    }
    if exact and len > available {
        return err(IoErr.unexpected_eof(needed: len, available: available))
    }
    const count = match len < available {
        true => len
        false => available
    }
    const start = c.position
    set c.position = start + count
    return ok(c.data.slice(start: start, end: c.position))
}
