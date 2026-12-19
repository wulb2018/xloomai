// 膜与 `<~`：改写另一个进程的内存，拆出时复原。

/// Go 渲染进程开放的参数区。
membrane RenderEngine @1 {
    from shared "Local\\x_portal_engine"
    /// 当前帧率。
    field fps: F32 at 0x08 read
    field mode: U8 at 0x04 write
    field lod_bias: F32 at 0x0C write
    field volume: F32 at 0x20 write layered
}

/// 把渲染进程调到能保持 60 帧的最高画质；拆出时复原。
strand PerfTuner @1 {
    need engine: RenderEngine@1

    weave {
        engine.mode <~ 1
        const biases: List[F32] = [4.0, 3.0, 2.0]
        for bias in biases {
            trial {
                engine.lod_bias <~ bias
                wait 100ms
                require engine.fps >= 60.0
            } otherwise {
                log("lod_bias 为 \{bias} 时帧率不够，已复原")
            }
        }
    }
}
