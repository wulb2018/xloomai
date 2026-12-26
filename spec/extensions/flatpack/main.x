use netstring
use packbits
use std.hash
use std.text

/// 平面归档中的普通文件，禁止路径、设备和链接。
pub record File {
    name: String
    data: Bytes
}

/// 所有失败都不返回部分内容。
pub choice Problem {
    invalid
    name_conflict
    over_budget
    damaged
    version
}

/// 只接受跨平台小写文件名。
pub fn safe(name: String) -> Bool {
    if name.is_empty() or name.bytes().len() > 100 or name.starts_with(".") or name.ends_with(".") {
        return false
    }
    for ch in name.chars() {
        if not "abcdefghijklmnopqrstuvwxyz0123456789_-.".contains("\{ch}") {
            return false
        }
    }
    const stem = name.split(sep: ".")[0]
    return not " con prn aux nul com0 com1 com2 com3 com4 com5 com6 com7 com8 com9 lpt0 lpt1 lpt2 lpt3 lpt4 lpt5 lpt6 lpt7 lpt8 lpt9 ".contains(
        " \{stem} ",
    )
}

/// 每个字段用 Netstring 定界，整个正文统一压缩。
pub fn pack(files: List[File]) -> Result[Bytes, Problem] {
    if files.len() > 128 {
        return err(Problem.over_budget)
    }
    var seen: Map[String, Bool] = Map.new()
    var pieces: List[Bytes] = []
    var total = 0
    for f in files {
        if not safe(f.name) or seen.contains(f.name) {
            return err(Problem.name_conflict)
        }
        seen.insert(key: f.name, value: true)
        for data in [f.name.bytes(), f.data] {
            if data.len() > 1048576 - total {
                return err(Problem.over_budget)
            }
            const field = netstring.encode(data).unwrap_or("".bytes())
            if field.is_empty() or field.len() > 1048576 - total {
                return err(Problem.over_budget)
            }
            pieces.push(field)
            set total = total + field.len()
        }
    }
    const body = Bytes.join(pieces)
    const encoded = packbits.encode(body).unwrap_or("".bytes())
    return ok(Bytes.join(["XAR1".bytes(), hash.sha256(body), encoded]))
}

fn read_field(data: Bytes, start: I64, limit: I64) -> Result[netstring.Frame, Problem] {
    return match netstring.read(data: data, start: start, limit: limit) {
        ok(frame) => ok(frame)
        err(_) => err(Problem.invalid)
    }
}

/// 在内存中先校验全部内容。调用者另行决定是否写文件。
pub fn unpack(data: Bytes, limit: I64) -> Result[List[File], Problem] {
    if data.len() < 36 or data.slice(start: 0, end: 4) != "XAR1".bytes() {
        return err(Problem.version)
    }
    if data.len() > 2097188 or limit < 0 or limit > 1048576 {
        return err(Problem.over_budget)
    }
    const body = match packbits.decode(data: data.slice(start: 36, end: data.len()), limit: limit) {
        ok(raw) => raw
        err(e) => {
            if e == packbits.Problem.limit_exceeded {
                return err(Problem.over_budget)
            }
            return err(Problem.damaged)
        }
    }
    if hash.sha256(body) != data.slice(start: 4, end: 36) {
        return err(Problem.damaged)
    }
    var seen: Map[String, Bool] = Map.new()
    var files: List[File] = []
    var i = 0
    while i < body.len() {
        if files.len() >= 128 {
            return err(Problem.over_budget)
        }
        const key = read_field(data: body, start: i, limit: 100)?
        const name = text.decode(key.payload).unwrap_or("")
        if not safe(name) or seen.contains(name) {
            return err(Problem.name_conflict)
        }
        seen.insert(key: name, value: true)
        const content = read_field(data: body, start: key.next, limit: limit)?
        files.push(File { name: name, data: content.payload })
        set i = content.next
    }
    return ok(files)
}
