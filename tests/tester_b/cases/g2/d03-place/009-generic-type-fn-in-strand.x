// case: 带泛型的类型上的函数写在线里
// stage: syntax
// expect: error X0025 @ 6
/// 一条线。
strand Demo @1 {
    fn Stack.empty[T]() -> Stack[T] {}
}
