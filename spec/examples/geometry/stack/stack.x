// 子模块 geometry.stack：别的模块要先 `use geometry.stack`，再写 `stack.Stack`。
// 只有写了 pub 的声明，别的模块才能用。

/// 一个后进先出的栈。
pub record Stack[T] {
    items: List[T]
}

/// 空栈。
pub fn Stack.empty[T]() -> Stack[T] {
    return Stack { items: [] }
}

/// 压入一个元素。
/// item: 要压入的元素
pub fn (var s: Stack[T]) push(item: T) {
    s.items.push(item)
}

/// 栈顶元素；栈为空时是 none。
pub fn (s: Stack[T]) top() -> Option[T] {
    return s.items.last()
}
