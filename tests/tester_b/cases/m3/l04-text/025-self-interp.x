// case: self 不能写进插值
// stage: types
// expect: error X0322 @ 10
/// 盒子。
strand Box @1 {
    weave {
    }

    fn show() {
        log("\{self}")
    }
}
