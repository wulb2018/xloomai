// case: 值本身就是线的字段时不用 copy
// stage: types
// expect: ok
/// 盒子。
strand Box @1 {
    var a: String = ""
    var b: String = ""

    weave {
    }

    fn move() {
        set a = b
    }
}
