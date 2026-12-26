use flatpack
use std.text

/// 一次事务中每个键只能出现一次，none 删除键。
pub record Change {
    key: String
    value: Option[Bytes]
}

/// 版本号和全部行属于同一份快照。
pub record Snapshot {
    revision: I64
    rows: List[flatpack.File]
}

/// 提交失败时调用者保留原快照。
pub choice Problem {
    invalid
    conflict
    capacity
    version
    key_error
}

fn valid(key: String) -> Bool {
    return flatpack.safe(key) and key != "revision"
}

fn save(revision: I64, rows: List[flatpack.File]) -> Result[Bytes, Problem] {
    if rows.len() > 127 {
        return err(Problem.capacity)
    }
    var all = [flatpack.File { name: "revision", data: "\{revision}".bytes() }]
    for row in rows {
        if not valid(row.name) {
            return err(Problem.key_error)
        }
        all.push(row)
    }
    return match flatpack.pack(all) {
        ok(body) => ok(Bytes.join(["XKV2".bytes(), body]))
        err(_) => err(Problem.capacity)
    }
}

/// 创建空库，首版序号为 0。
pub fn create() -> Result[Bytes, Problem] {
    return save(revision: 0, rows: [])
}

fn read_rows(image: Bytes, magic: String) -> Result[List[flatpack.File], Problem] {
    if image.len() < 4 or image.slice(start: 0, end: 4) != magic.bytes() {
        return err(Problem.version)
    }
    if image.len() > 2097192 {
        return err(Problem.capacity)
    }
    return match flatpack.unpack(data: image.slice(start: 4, end: image.len()), limit: 1048576) {
        ok(files) => ok(files)
        err(_) => err(Problem.invalid)
    }
}

/// 只读取版本 2，旧版本必须显式迁移。
pub fn open(image: Bytes) -> Result[Snapshot, Problem] {
    const all = read_rows(image: image, magic: "XKV2")?
    if all.is_empty() or all[0].name != "revision" {
        return err(Problem.invalid)
    }
    const digits = text.decode(all[0].data).unwrap_or("")
    const revision = text.parse_int(digits).unwrap_or(-1)
    if revision < 0 or digits != "\{revision}" {
        return err(Problem.invalid)
    }
    var rows: List[flatpack.File] = []
    for i in 1..all.len() {
        rows.push(all[i])
    }
    return ok(Snapshot { revision: revision, rows: rows })
}

/// 将旧库转换为独立的新副本，回读核对后才交付。
pub fn upgrade_v1(image: Bytes) -> Result[Bytes, Problem] {
    const rows = read_rows(image: image, magic: "XKV1")?
    const next = save(revision: 0, rows: rows)?
    const check = open(next)?
    if check.revision != 0 or check.rows != rows {
        return err(Problem.invalid)
    }
    return ok(next)
}

/// 对当前快照执行一批更改。持久化时须由唯一写者检查并原子替换。
pub fn commit(image: Bytes, expected: I64, changes: List[Change]) -> Result[Bytes, Problem] {
    const before = open(image)?
    if before.revision != expected {
        return err(Problem.conflict)
    }
    if expected == 9223372036854775807 or changes.len() > 127 {
        return err(Problem.capacity)
    }
    var seen: Map[String, Bool] = Map.new()
    var total = 0
    for change in changes {
        if not valid(change.key) or seen.contains(change.key) {
            return err(Problem.key_error)
        }
        seen.insert(key: change.key, value: true)
        match change.value {
            none => {}
            some(data) => {
                if data.len() > 1048576 - total {
                    return err(Problem.capacity)
                }
                set total = total + data.len()
            }
        }
    }
    var rows: List[flatpack.File] = []
    for row in before.rows {
        if not seen.contains(row.name) {
            rows.push(row)
        }
    }
    for change in changes {
        match change.value {
            none => {}
            some(data) => rows.push(flatpack.File { name: change.key, data: data })
        }
    }
    return save(revision: expected + 1, rows: rows)
}
