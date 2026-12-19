// case: together 可以写在织入体里
// stage: syntax
// expect: ok
/// 一条线。
strand Panel @1 {
    weave {
        const r = together {
            left: 1
            right: 2
        }
    }
}
