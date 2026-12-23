/// 文字做键的表：数每个词出现几次。
strand Bench @1 {
    /// 返回有几个不同的词、出现最多的次数。
    /// n: 一共几个词
    tool run(n: I64) -> String {
        var words: List[String] = []
        for i in 0..1000 {
            words.push("word\{i * 7919}")
        }
        var m: Map[String, I64] = Map.new()
        var x = 1
        for i in 0..n {
            set x = ((x * 1103515245) + 12345) % 2147483648
            const w = words[x / 65536 % 1000]
            m.insert(key: w, value: m.get(w).unwrap_or(0) + 1)
        }
        var most = 0
        for v in m.values() {
            if v > most {
                set most = v
            }
        }
        return "\{m.len()} \{most}"
    }
}
