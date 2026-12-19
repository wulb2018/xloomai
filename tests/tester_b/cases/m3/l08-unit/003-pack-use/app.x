use demo.math

/// 盒子。
strand Box @1 {
    weave {
        const n = math.twice(n: 3)
        log("\{n}")
    }
}
