// case: 字符串存进线的字段要 copy
// stage: types
// expect: error X0710 @ 12
/// 盒子。
strand Box @1 {
    var name: String = ""

    weave {
    }

    fn put(s: String) {
        set name = s
    }
}
