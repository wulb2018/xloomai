// case: lambda 调用不等待的函数、互相递归不等待的函数不报 X0442
// stage: types
// expect: ok
fn even(n: I64) -> Bool {
    if n == 0 {
        return true
    }
    return odd(n - 1)
}

fn odd(n: I64) -> Bool {
    if n == 0 {
        return false
    }
    return even(n - 1)
}

fn filter_evens(xs: List[I64]) -> List[I64] {
    return xs.filter(|x| even(x))
}