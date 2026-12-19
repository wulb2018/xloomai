// case: 嵌套很深的块
// stage: lower
// expect: ok
fn f(n: I64) -> I64 {
    var m = n
    if m > 0 {
        while m > 1 {
            if m > 2 {
                if m > 3 {
                    set m = m - 1
                } else {
                    set m = 0
                }
            } else {
                set m = 0
            }
        }
    }
    return m
}
