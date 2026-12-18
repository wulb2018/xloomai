// case: 记录可以带泛型和版本
// stage: syntax
// expect: ok
record Pair[T, U] @1 {
    left: T
    right: U
}

record Plain {
    n: I64
}
