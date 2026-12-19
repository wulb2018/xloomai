// case: 推进线的列表也要 copy
// stage: types
// expect: error X0710 @ 13
/// 盒子。
strand Box @1 {
    var xs: List[String] = []

    weave {
    }

    fn add(s: String) {
        xs.push(item: copy(s))
        xs.push(item: s)
    }
}
