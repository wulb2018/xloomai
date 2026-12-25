// 读取获准目录里的文本，保留提供方实际取得的错误信息。
use std.system

/// 只读取用户放行的文件夹。
strand Reader @1 {
    need files: system.Folder@1

    /// 按相对路径读取 UTF-8 文本。
    /// path: 相对于放行目录的文件名
    tool text(path: String) -> Result[String, system.SystemErr] {
        return files.read_text(path)
    }
}
