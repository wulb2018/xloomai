use std.ipc
use std.system

/// 读取已授权对象开头的 16 个字节，结果是独立副本。
strand Prefix @1 {
    need views: ipc.Views@1

    /// 不接受地址、路径或对象编号。
    tool prefix() -> Result[Bytes, system.SystemErr] uses fire {
        const part = ipc.Region { offset: 0, length: 16 }
        resource region_id = fire views.open(
            source: ipc.Source.bound,
            region: part,
            rights: ipc.Rights.snapshot,
            sharing: ipc.Sharing.private_pages,
        )?
            compensate none
        const result = views.read(id: region_id, region: part)
        views.close(region_id)
        return result
    }
}
