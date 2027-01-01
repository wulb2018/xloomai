/// 映射里的列表：取出来、加一项、放回去。
strand Bench @1 {
    /// 返回列表的长度、各项的和。
    /// n: 加几次
    tool run(n: I64) -> String {
        var uses_of: Map[String, List[I64]] = Map.new()
        for i in 0..n {
            var xs = uses_of.get("main").unwrap_or([])
            xs.push(i)
            uses_of.insert(key: "main", value: xs)
        }
        const all = uses_of.get("main").unwrap_or([])
        var sum = 0
        for v in all {
            set sum = sum + v
        }
        return "\{all.len()} \{sum}"
    }
}
