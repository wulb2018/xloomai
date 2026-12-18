// case: 膜的字段可以读、写、分层写，偏移可以是十进制或十六进制
// stage: syntax
// expect: ok
/// 渲染进程的参数区。
membrane RenderEngine @1 {
    from shared "portal"
    /// 当前帧率。
    field fps: F32 at 0x08 read
    field mode: U8 at 4 write
    field volume: F32 at 0x20 write layered
}
