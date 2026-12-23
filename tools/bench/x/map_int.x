/// 整数做键的表：一半是插入，一半是查找。
strand Bench @1 {
    /// 返回表的大小、查到几次、查到的值的和。
    /// n: 插入和查找各几次
    tool run(n: I64) -> String {
        var m: Map[I64, I64] = Map.new()
        var x = 1
        for i in 0..n {
            set x = ((x * 1103515245) + 12345) % 2147483648
            m.insert(key: x % (n * 2), value: i)
        }
        var hits = 0
        var sum = 0
        for i in 0..n {
            set x = ((x * 1103515245) + 12345) % 2147483648
            match m.get(x % (n * 2)) {
                some(v) => {
                    set hits = hits + 1
                    set sum = sum + v
                }
                none => {}
            }
        }
        return "\{m.len()} \{hits} \{sum}"
    }
}
