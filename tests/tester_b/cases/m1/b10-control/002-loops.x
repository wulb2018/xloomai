// case: for、while、break 和 continue
// stage: syntax
// expect: ok
fn f(items: List[I64]) {
    for item in items {
        if item == 0 {
            continue
        }
        if item > 10 {
            break
        }
    }
    for k in 0..10 {
        return k
    }
    var i = 0
    while i < 10 {
        set i = i + 1
    }
}
