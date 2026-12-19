// case: 线里用到的记录能降级
// stage: lower
// expect: ok
record Point {
    x: I64
}

/// 盒子。
strand Box @1 {
    var p: Point = Point { x: 1 }

    weave {
        log("\{p.x}")
    }
}
