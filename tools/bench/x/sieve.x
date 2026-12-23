/// 列表读写：筛出素数。
strand Bench @1 {
    /// n 以内有几个素数，最大的是哪个。
    /// n: 到几为止
    tool run(n: I64) -> String {
        var crossed: List[Bool] = []
        for i in 0..=n {
            crossed.push(false)
        }
        var count = 0
        var last = 0
        for i in 2..=n {
            if not crossed[i] {
                set count = count + 1
                set last = i
                var j = i * i
                while j <= n {
                    set crossed[j] = true
                    set j = j + i
                }
            }
        }
        return "\{count} \{last}"
    }
}
