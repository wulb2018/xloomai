// std.io 的内存读写部分。只处理已有的 Bytes，不打开文件或连接。
use std.text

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

/// 有上限的字节队列。用 buffer 创建，字段由方法维护。
pub record Buffer {
    capacity: I64
    storage: List[U8]
    head: I64
    size: I64
    finished: Bool
    delimiter: U8
    scanned: I64
}

/// would_block 表示暂时无法完成，应先读走数据或继续提供输入。
pub choice BufferErr {
    invalid_capacity
    invalid_state
    invalid_length
    would_block
    too_large
    closed
    unexpected_eof(needed: I64, available: I64)
    invalid_utf8
}

/// 创建空队列。容量按字节计，必须为正，实际存储随写入增长。
pub fn buffer(capacity: I64) -> Result[Buffer, BufferErr] {
    if capacity <= 0 {
        return err(BufferErr.invalid_capacity)
    }
    return ok(Buffer {
        capacity: capacity,
        storage: [],
        head: 0,
        size: 0,
        finished: false,
        delimiter: 0,
        scanned: 0,
    })
}

// 字段可以由记录字面量构造。索引前先确认已有数据确实落在存储内。
fn (b: Buffer) check_state() -> Result[Unit, BufferErr] {
    const n = b.storage.len()
    if b.capacity <= 0 or b.head < 0 or b.head >= b.capacity or n > b.capacity {
        return err(BufferErr.invalid_state)
    }
    if b.size < 0 or b.size > n or b.scanned < 0 or b.scanned > b.size {
        return err(BufferErr.invalid_state)
    }
    if n < b.capacity and b.head > n - b.size {
        return err(BufferErr.invalid_state)
    }
    return ok(())
}

// offset 在 0 到 capacity 之间。避免 head + offset 在回绕前溢出。
fn (b: Buffer) index_of(offset: I64) -> I64 {
    const tail = b.capacity - b.head
    if offset >= tail {
        return offset - tail
    }
    return b.head + offset
}

/// 写入能放下的前缀，返回实际写入的字节数。非空输入遇到满队列时报告 would_block。
pub fn (var b: Buffer) write(data: Bytes) -> Result[I64, BufferErr] {
    return b.put(data: data, all: false)
}

/// 一次写完。输入大于总容量时报告 too_large，暂时放不下时报告 would_block。失败时不写入。
pub fn (var b: Buffer) write_all(data: Bytes) -> Result[Unit, BufferErr] {
    b.put(data: data, all: true)?
    return ok(())
}

fn (var b: Buffer) put(data: Bytes, all: Bool) -> Result[I64, BufferErr] {
    b.check_state()?
    if b.finished {
        return err(BufferErr.closed)
    }
    if all and data.len() > b.capacity {
        return err(BufferErr.too_large)
    }
    const free = b.capacity - b.size
    if data.len() > free and (all or free == 0) {
        return err(BufferErr.would_block)
    }
    const count = match data.len() < free {
        true => data.len()
        false => free
    }
    for i in 0..count {
        const at = b.index_of(b.size + i)
        const byte = data.get(i).unwrap_or(0)
        if at == b.storage.len() {
            b.storage.push(byte)
        } else {
            set b.storage[at] = byte
        }
    }
    set b.size = b.size + count
    return ok(count)
}

/// 表示输入结束。可以重复调用，已经放入的字节还能读完。
pub fn (var b: Buffer) finish() {
    set b.finished = true
}

fn (b: Buffer) prefix(count: I64) -> Bytes {
    var out: List[U8] = []
    for i in 0..count {
        out.push(b.storage[b.index_of(i)])
    }
    return Bytes.of(out)
}

fn (var b: Buffer) consume(count: I64) {
    if count == 0 {
        return
    }
    // 已读空时从头复用现有存储，避免小批量写入反复扩容。
    set b.head = match count == b.size {
        true => 0
        false => b.index_of(count)
    }
    set b.size = b.size - count
    set b.scanned = 0
}

fn (var b: Buffer) take_front(count: I64) -> Bytes {
    const data = b.prefix(count)
    b.consume(count)
    return data
}

/// 正长度读取在输入已结束且无剩余时返回 none，暂时无数据时报告 would_block。
pub fn (var b: Buffer) read(len: I64) -> Result[Option[Bytes], BufferErr] {
    b.check_state()?
    if len < 0 {
        return err(BufferErr.invalid_length)
    }
    if len > 0 and b.size == 0 {
        if b.finished {
            return ok(none)
        }
        return err(BufferErr.would_block)
    }
    const count = match len < b.size {
        true => len
        false => b.size
    }
    return ok(some(b.take_front(count)))
}

/// 必须取满 len 个字节。还可以等待输入时报告 would_block，结束后不足时报 unexpected_eof。
pub fn (var b: Buffer) read_exact(len: I64) -> Result[Bytes, BufferErr] {
    b.check_state()?
    if len < 0 {
        return err(BufferErr.invalid_length)
    }
    if len > b.capacity {
        return err(BufferErr.too_large)
    }
    if len > b.size {
        if b.finished {
            return err(BufferErr.unexpected_eof(needed: len, available: b.size))
        }
        return err(BufferErr.would_block)
    }
    return ok(b.take_front(len))
}

// 只重查上次停止点以后的字节。换分隔符或移走前缀后重新开始。
fn (var b: Buffer) record_size(delimiter: U8) -> Result[I64, BufferErr] {
    b.check_state()?
    if b.delimiter != delimiter {
        set b.delimiter = delimiter
        set b.scanned = 0
    }
    while b.scanned < b.size {
        if b.storage[b.index_of(b.scanned)] == delimiter {
            return ok(b.scanned + 1)
        }
        set b.scanned = b.scanned + 1
    }
    if b.finished {
        return ok(b.size)
    }
    if b.size == b.capacity {
        return err(BufferErr.too_large)
    }
    return err(BufferErr.would_block)
}

/// 返回到第一个分隔字节为止的数据，包含分隔字节。结束时交付最后一段，然后返回 none。
pub fn (var b: Buffer) read_until(delimiter: U8) -> Result[Option[Bytes], BufferErr] {
    const count = b.record_size(delimiter)?
    if count == 0 {
        return ok(none)
    }
    return ok(some(b.take_front(count)))
}

/// 按 LF 分行，去掉 LF 或 CRLF。整行到齐后才解码，非法 UTF-8 保留原始字节。
pub fn (var b: Buffer) read_line() -> Result[Option[String], BufferErr] {
    const count = b.record_size(10)?
    if count == 0 {
        return ok(none)
    }
    var end = count
    if b.storage[b.index_of(end - 1)] == 10 {
        set end = end - 1
        if end > 0 and b.storage[b.index_of(end - 1)] == 13 {
            set end = end - 1
        }
    }
    const line = text.decode(b.prefix(end)) else {
        return err(BufferErr.invalid_utf8)
    }
    b.consume(count)
    return ok(some(line))
}

/// 按各段容量依次取出字节。保留空段，未填满的尾段也保留。
pub fn (var b: Buffer) read_vectored(lengths: List[I64]) -> Result[Option[List[Bytes]], BufferErr] {
    b.check_state()?
    var requested = false
    for n in lengths {
        if n < 0 {
            return err(BufferErr.invalid_length)
        }
        if n > 0 {
            set requested = true
        }
    }
    if requested and b.size == 0 {
        if b.finished {
            return ok(none)
        }
        return err(BufferErr.would_block)
    }
    var parts: List[Bytes] = []
    for n in lengths {
        const count = match n < b.size {
            true => n
            false => b.size
        }
        parts.push(b.take_front(count))
    }
    return ok(some(parts))
}

/// 写入拼接后能放下的前缀。只在非空输入完全写不进时返回 would_block。
pub fn (var b: Buffer) write_vectored(parts: List[Bytes]) -> Result[I64, BufferErr] {
    b.check_state()?
    if b.finished {
        return err(BufferErr.closed)
    }
    const before = b.size
    for part in parts {
        if part.len() > 0 {
            if b.size == b.capacity and b.size > before {
                break
            }
            b.write(part)?
        }
    }
    return ok(b.size - before)
}

/// 从给定游标复制至多 limit 个字节，返回实际推进后的游标。原游标是值参数。
pub fn (var b: Buffer) copy_from(source: Cursor, limit: I64) -> Result[Cursor, BufferErr] {
    b.check_state()?
    if b.finished {
        return err(BufferErr.closed)
    }
    if limit < 0 {
        return err(BufferErr.invalid_length)
    }
    if source.position < 0 {
        return err(BufferErr.invalid_state)
    }
    if limit == 0 or source.position >= source.data.len() {
        return ok(source)
    }
    const free = b.capacity - b.size
    if free == 0 {
        return err(BufferErr.would_block)
    }
    const count = match free < limit {
        true => free
        false => limit
    }
    var next = source
    const part = next.read(count) else {
        return err(BufferErr.invalid_state)
    }
    b.write_all(part)?
    return ok(next)
}
