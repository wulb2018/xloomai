// x86_64-pc-windows-msvc 的 X 值类型，跨 C 边界须逐字段转换。

/// C 结构体 x_watch_batch，大小 4112 字节，对齐 4 字节。
pub record WatchBatch {
    /// C 字段 platform，偏移 0 字节，大小 4 字节。
    platform: U32
    /// C 字段 status，偏移 4 字节，大小 4 字节。
    status: U32
    /// C 字段 os_code，偏移 8 字节，大小 4 字节。
    os_code: U32
    /// C 字段 used，偏移 12 字节，大小 4 字节。
    used: U32
    /// C 字段 data，偏移 16 字节，大小 4096 字节。
    data: List[U8] len 4096..=4096
}

/// 本地 C 适配器的接口，使用前须单独绑定并放行。
pub interface NativeApi @1 {
    /// 调用 C 函数 x_watch。
    fn observe(timeout_ms: U32) -> Result[WatchBatch, I32] uses fire
}
