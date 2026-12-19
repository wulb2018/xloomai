// case: 类型上的函数可以有多个泛型参数
// stage: syntax
// expect: ok
fn Pair.of[A, B](left: A, right: B) -> Pair[A, B] {}
