// case: 泛型类型上可以写会修改接收者的方法
// stage: syntax
// expect: ok
fn (var s: Stack[T]) push(item: T) {}
