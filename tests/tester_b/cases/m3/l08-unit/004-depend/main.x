use lib

/// 盒子。
strand Box @1 {
    weave {
        const n = lib.inc(n: 1)
        log("\{n}")
    }
}
