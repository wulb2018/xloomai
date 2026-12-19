// case: 整数存进线不用 copy
// stage: types
// expect: ok
/// 盒子。
strand Box @1 {
    var n: I64 = 0

    weave {
    }

    fn put(x: I64) {
        set n = x
    }
}
