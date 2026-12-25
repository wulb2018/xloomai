// 在同一次打开的文件中，从指定位置取一段字节。
use std.system

/// 文件改名时仍读取打开的那个对象。
strand Sample @1 {
    need files: system.Readers@1

    /// 返回指定位置的最多 64 字节，并保留末尾标志。
    /// path: 放行目录下的相对路径
    /// start: 起始字节位置
    tool sample(path: String, start: I64) -> Result[system.ReadChunk, system.SystemErr] {
        resource file = files.open(path)?
        const part = files.read_at(id: file, start: start, len: 64)
        files.close(file)
        return part
    }
}
