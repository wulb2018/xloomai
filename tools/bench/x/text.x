use std.text

/// 字符串：拼出一份表格，再拆开算一遍。
strand Bench @1 {
    /// 返回文字的长度和各列的和。
    /// n: 几行
    tool run(n: I64) -> String {
        var table = ""
        for i in 0..n {
            set table = "\{table}\{i},name\{i % 97},\{i * 3}\n"
        }
        var a = 0
        var b = 0
        var c = 0
        for line in table.split("\n") {
            if line.is_empty() {
                continue
            }
            const parts = line.split(",")
            set a = a + text.parse_int(parts[0]).unwrap_or(0)
            set b = b + parts[1].len()
            set c = c + text.parse_int(parts[2]).unwrap_or(0)
        }
        return "\{table.len()} \{a} \{b} \{c}"
    }
}
