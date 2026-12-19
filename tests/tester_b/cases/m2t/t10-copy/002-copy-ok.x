// case: 写了 copy 就可以存进线
// stage: types
// expect: ok
/// 盒子。
strand Box @1 {
    var name: String = ""

    weave {
    }

    fn put(s: String) {
        set name = copy(s)
    }
}
