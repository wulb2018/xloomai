// case: push、pop、first、last
// stage: lower
// expect: ok
fn f() -> I64 {
    var xs: List[I64] = []
    xs.push(item: 1)
    xs.push(item: 2)
    const a = xs.first() else {
        return 0
    }
    const b = xs.last() else {
        return 0
    }
    const c = xs.pop() else {
        return 0
    }
    return a + b + c
}
