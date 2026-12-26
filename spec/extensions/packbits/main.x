/// 错误不交付部分结果。
pub choice Problem {
    truncated
    limit_exceeded
}

/// PackBits 编码，连续三字节起压缩，原文至多 1 MiB。
pub fn encode(data: Bytes) -> Result[Bytes, Problem] {
    if data.len() > 1048576 {
        return err(Problem.limit_exceeded)
    }
    const input = data.list()
    var out: List[U8] = []
    var i = 0
    while i < input.len() {
        const begin = i
        var tag: U8 = 0
        if input.len() - i >= 3 and input[i] == input[i + 1] and input[i] == input[i + 2] {
            set tag = 254
            set i = i + 3
            while i < input.len() and tag > 129 and input[i] == input[begin] {
                set tag = tag - 1
                set i = i + 1
            }
            out.push(tag)
            out.push(input[begin])
        } else {
            set i = i + 1
            while i < input.len() and tag < 127 {
                if input.len() - i >= 3 and input[i] == input[i + 1] and input[i] == input[i + 2] {
                    break
                }
                set tag = tag + 1
                set i = i + 1
            }
            out.push(tag)
            for j in begin..i {
                out.push(input[j])
            }
        }
    }
    return ok(Bytes.of(out))
}

/// 解码时同时限制输入和输出。控制字节 128 是空操作。
pub fn decode(data: Bytes, limit: I64) -> Result[Bytes, Problem] {
    if data.len() > 2097152 or limit < 0 or limit > 1048576 {
        return err(Problem.limit_exceeded)
    }
    const input = data.list()
    var out: List[U8] = []
    var i = 0
    while i < input.len() {
        const tag = input[i]
        set i = i + 1
        if tag == 128 {
            continue
        }
        var left: U8 = tag
        if tag < 128 {
            set left = tag + 1
        } else {
            set left = (255 - tag) + 2
        }
        while left > 0 {
            if i >= input.len() {
                return err(Problem.truncated)
            }
            if out.len() == limit {
                return err(Problem.limit_exceeded)
            }
            out.push(input[i])
            if tag < 128 {
                set i = i + 1
            }
            set left = left - 1
        }
        if tag > 128 {
            set i = i + 1
        }
    }
    return ok(Bytes.of(out))
}
