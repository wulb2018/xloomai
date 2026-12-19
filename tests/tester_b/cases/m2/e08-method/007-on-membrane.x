// case: 给膜加方法
// stage: names
// expect: error X0175 @ 10
/// 渲染参数。
membrane RenderEngine @1 {
    from shared "engine"
    field fps: F32 at 8 read
}

fn (e: RenderEngine) read_fps() {
}
