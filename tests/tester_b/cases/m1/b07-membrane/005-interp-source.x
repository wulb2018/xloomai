// case: 共享内存的名字不能含插值
// stage: syntax
// expect: error X0020 @ 6
/// 参数区。
membrane Engine @1 {
    from shared "portal_\{name}"
}
