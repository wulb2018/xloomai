// case: from shared 必须是膜的第一行
// stage: syntax
// expect: error X0020 @ 6
/// 参数区。
membrane Engine @1 {
    field fps: F32 at 0 read
    from shared "portal"
}
