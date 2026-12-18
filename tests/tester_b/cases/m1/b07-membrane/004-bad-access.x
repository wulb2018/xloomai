// case: 膜的字段权限写错
// stage: syntax
// expect: error X0020 @ 7
/// 参数区。
membrane Engine @1 {
    from shared "portal"
    field fps: F32 at 0 exec
}
