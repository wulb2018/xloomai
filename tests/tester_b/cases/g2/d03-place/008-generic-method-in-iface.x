// case: 泛型接收者的方法写在接口里
// stage: syntax
// expect: error X0025 @ 6
/// 栈服务。
interface StackApi @1 {
    fn (s: Stack[T]) top() -> Option[T]
}
