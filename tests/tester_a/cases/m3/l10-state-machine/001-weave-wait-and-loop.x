// case: 织入体包含多次 wait、循环内 wait 以及跨 wait 存活的局部变量
// stage: lower
// expect: ok
/// 等待状态机线。
strand Waiter @1 {
    var ticks: I64 = 0

    weave {
        const base: I64 = 10
        wait 50ms
        var i: I64 = 0
        while i < 3 {
            wait 20ms
            set ticks = ticks + base + i
            set i = i + 1
        }
        log("ticks=\{ticks}")
    }
}