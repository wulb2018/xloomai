/// 0 到 255 的两个数按位异或。写这个程序时 X 还没有异或，所以用算术一位一位地算。
fn xor(a: I64, b: I64) -> I64 {
    var x = a
    var y = b
    var bit = 1
    var out = 0
    while bit < 256 {
        set out = out + (((x + y) % 2) * bit)
        set x = x / 2
        set y = y / 2
        set bit = bit * 2
    }
    return out
}

/// 1 MB 数据的 FNV-1a 散列（32 位）。
strand Bench @1 {
    /// 返回散列值。
    /// n: 把 1 MB 数据算几遍
    tool run(n: I64) -> String {
        var data: List[U8] = []
        var x = 1
        for i in 0..1048576 {
            set x = ((x * 1103515245) + 12345) % 2147483648
            data.push(narrow[U8](x / 65536 % 256).unwrap_or(0))
        }
        var h = 2166136261
        for i in 0..n {
            for b in data {
                const low = h % 256
                set h = ((h - low + xor(a: low, b: widen[I64](b))) * 16777619) % 4294967296
            }
        }
        return "\{h}"
    }
}
