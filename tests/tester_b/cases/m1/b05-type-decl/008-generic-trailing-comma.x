// case: 泛型参数表不能写末尾逗号
// stage: syntax
// expect: error X0020 @ 4
record Pair[T,] {
    left: T
}
