use std.os

/// 单个目录项的变化。改名两端可能分批、缺失或来自不同观察期。
pub choice Kind {
    added
    removed
    changed
    moved_from
    moved_to
}

/// native 是原始动作或掩码。cookie 只在 Linux 改名时可用于关联。
pub record Change {
    kind: Kind
    name: os.OsString
    native: I64
    cookie: Option[I64]
}

/// 单批提示。超时不保证目录没有变化。
pub choice Notice {
    changes(items: List[Change])
    timeout
    rescan
    cancelled
    failed(platform: U32, code: U32)
}

fn word(data: List[U8], i: I64) -> I64 {
    const low: I64 = widen(data[i])
    const high: I64 = widen(data[i + 1])
    return low + (high * 256)
}

fn number(data: List[U8], i: I64) -> I64 {
    return word(data: data, i: i) + (word(data: data, i: i + 2) * 65536)
}

fn windows(data: List[U8], used: I64) -> Notice {
    var items: List[Change] = []
    var i = 0
    while i < used {
        if used - i < 12 {
            return Notice.rescan
        }
        const next = number(data: data, i: i)
        const action = number(data: data, i: i + 4)
        const size = number(data: data, i: i + 8)
        const end = i + 12 + size
        if size == 0 or size % 2 != 0 or end > used or action < 1 or action > 5 {
            return Notice.rescan
        }
        var pos = i + 12
        var units: List[U16] = []
        while pos < end {
            const u = word(data: data, i: pos)
            if u == 0 or u == 47 or u == 92 {
                return Notice.rescan
            }
            units.push(narrow[U16](u).unwrap_or(0))
            set pos = pos + 2
        }
        var k = Kind.changed
        if action == 1 {
            set k = Kind.added
        }
        if action == 2 {
            set k = Kind.removed
        }
        if action == 4 {
            set k = Kind.moved_from
        }
        if action == 5 {
            set k = Kind.moved_to
        }
        items.push(Change { kind: k, name: os.OsString.windows(units), native: action, cookie: none })
        if next == 0 {
            if used - end > 3 {
                return Notice.rescan
            }
            return Notice.changes(items)
        }
        if next % 4 != 0 or next < size + 12 or next > size + 15 or i + next >= used {
            return Notice.rescan
        }
        set i = i + next
    }
    return Notice.rescan
}

fn bit(mask: I64, flag: I64) -> Bool {
    return (mask / flag) % 2 == 1
}

fn linux(data: List[U8], used: I64) -> Notice {
    var items: List[Change] = []
    var i = 0
    while i < used {
        if used - i < 16 {
            return Notice.rescan
        }
        const wd = number(data: data, i: i)
        const mask = number(data: data, i: i + 4)
        const pair = number(data: data, i: i + 8)
        const size = number(data: data, i: i + 12)
        var pos = i + 16
        const end = pos + size
        if wd == 0 or wd >= 2147483648 or size == 0 or size % 4 != 0 or end > used {
            return Notice.rescan
        }
        // 除 IN_ISDIR 外只接受订阅的子项事件，溢出、根变化与未知位均需重扫。
        const flags = mask % 1073741824
        if mask >= 2147483648 or flags >= 1024 or flags % 64 > 6 or flags % 2 != 0 or flags == 0 {
            return Notice.rescan
        }
        var bytes: List[U8] = []
        while pos < end and data[pos] != 0 {
            if data[pos] == 47 {
                return Notice.rescan
            }
            bytes.push(data[pos])
            set pos = pos + 1
        }
        if bytes.len() == 0 or pos == end {
            return Notice.rescan
        }
        while pos < end {
            if data[pos] != 0 {
                return Notice.rescan
            }
            set pos = pos + 1
        }
        var k = Kind.changed
        var cookie: Option[I64] = none
        if bit(mask: mask, flag: 256) {
            set k = Kind.added
        }
        if bit(mask: mask, flag: 512) {
            set k = Kind.removed
        }
        if bit(mask: mask, flag: 64) {
            set k = Kind.moved_from
        }
        if bit(mask: mask, flag: 128) {
            set k = Kind.moved_to
        }
        if pair != 0 and (bit(mask: mask, flag: 64) or bit(mask: mask, flag: 128)) {
            set cookie = some(pair)
        }
        items.push(Change { kind: k, name: os.OsString.linux(Bytes.of(bytes)), native: mask, cookie: cookie })
        set i = end
    }
    return Notice.changes(items)
}

/// 始终只读 used 指定的前缀。任何一条损坏都放弃整批。
pub fn decode(batch: WatchBatch) -> Notice {
    const used: I64 = widen(batch.used)
    if (batch.platform != 1 and batch.platform != 2) or used > 4096 or batch.data.len() != 4096 {
        return Notice.rescan
    }
    if batch.status != 0 {
        if used != 0 {
            return Notice.rescan
        }
        if batch.status == 1 {
            return Notice.timeout
        }
        if batch.status == 3 {
            return Notice.cancelled
        }
        if batch.status == 4 {
            return Notice.failed(platform: batch.platform, code: batch.os_code)
        }
        return Notice.rescan
    }
    if used == 0 {
        return Notice.rescan
    }
    if batch.platform == 1 {
        return windows(data: batch.data, used: used)
    }
    return linux(data: batch.data, used: used)
}

/// 目录由宿主按绑定和本次调用提供。
strand Watch @1 {
    need api: NativeApi@1

    /// 等待一批变化提示，上限 30 秒。
    tool once(timeout_ms: U32) -> Result[Notice, I32] uses fire {
        const raw = fire api.observe(timeout_ms)
            compensate none
        return ok(decode(raw?))
    }
}
