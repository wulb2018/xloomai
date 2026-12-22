// case: 006-generic-member
// stage: types
// expect: error X0454 @ 9
// expect: error X0454 @ 15

/// remote 接口成员带泛型参数报 X0454。
pub interface RemGen @1 remote {
    /// 泛型成员。
    fn id[T](x: T) -> T
}

/// 非 remote 接口成员带泛型参数同样报 X0454。
pub interface LocGen @1 {
    /// 泛型成员。
    fn id[T](x: T) -> T
}
