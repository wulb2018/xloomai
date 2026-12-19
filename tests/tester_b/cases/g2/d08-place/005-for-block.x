// case: together 可以写在 for 块里
// stage: syntax
// expect: ok
fn f(items: List[I64]) {
    for item in items {
        const r = together {
            left: item
        }
    }
}
