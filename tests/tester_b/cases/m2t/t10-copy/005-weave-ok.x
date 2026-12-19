// case: 织入体里创建的值不用 copy
// stage: types
// expect: ok
/// 盒子。
strand Box @1 {
    var name: String = ""

    weave {
        set name = "hi"
    }
}
