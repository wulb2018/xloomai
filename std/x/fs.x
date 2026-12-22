// 标准库 std.fs：读写用户放行的文件夹（spec/fs.md）。
//
// 这里只有接口和类型。`Folder` 由宿主提供：线写 `need photos: std.fs.Folder@1`，用户放行哪个文件夹，
// 这个依赖就是哪个文件夹。线碰不到别的地方。

use std.time

/// 文件夹里的一项。
pub record Entry {
    /// 路径，相对于放行的文件夹，用 `/` 分隔，例如 `2025/海边.jpg`。
    path: String
    /// 是不是文件夹。
    is_folder: Bool
    /// 字节数，文件夹是 0。
    size: I64
    /// 最后一次修改的时刻。
    modified: time.Instant
}

/// 没有做成的原因。
pub choice FsErr {
    /// 路径不合规定（fs.md 第 3 节）。
    bad_path(path: String)
    /// 没有这个文件或者文件夹。
    missing(path: String)
    /// 已经有同名的了。
    exists(path: String)
    /// 要的是文件，这里却是文件夹；或者反过来。
    wrong_kind(path: String)
    /// 不是 UTF-8 文本，改用 `read`。
    not_text(path: String)
    /// 超过了一次能读写的大小，改用 `read` 分段读。
    too_large(path: String)
    /// 用户只放行了读，或者系统不让。
    denied(path: String)
    /// 别的程序正在用这个文件。
    busy(path: String)
    /// 别的原因，例如磁盘满了。
    failed(reason: String)
}

/// 用户放行的一个文件夹，由宿主提供（fs.md 第 2 节）。`path` 都相对于这个文件夹，空字符串是它自己。
pub interface Folder @1 {
    /// 它在电脑上的完整路径，给用户看，或者拼在传给别的程序的参数里。
    fn place() -> String
    /// 用户放行了写没有。
    fn can_write() -> Bool
    /// 一个文件夹里直接有的东西，不包括更里面的，按路径排序。
    /// path: 文件夹
    fn list(path: String) -> Result[List[Entry], FsErr]
    /// 一个文件或者文件夹的情况。
    /// path: 路径
    fn about(path: String) -> Result[Entry, FsErr]
    /// 读一个文本文件的全文。
    /// path: 文件
    fn read_text(path: String) -> Result[String, FsErr]
    /// 读一段内容。读到了文件末尾时比要的短，已经在末尾时是空的。
    /// path: 文件
    /// start: 从第几个字节开始，第一个是 0
    /// len: 最多读几个字节
    fn read(path: String, start: I64, len: I64) -> Result[Bytes, FsErr]
    /// 把整个文件写成这样，没有就新建。
    /// path: 文件
    /// data: 新的内容
    fn write(path: String, data: Bytes) -> Result[Unit, FsErr] uses fire
    /// 接在文件的末尾，没有就新建。
    /// path: 文件
    /// data: 要接上的内容
    fn append(path: String, data: Bytes) -> Result[Unit, FsErr] uses fire
    /// 新建文件夹，中间没有的也一起建。已经有了也算做成。
    /// path: 文件夹
    fn make_folder(path: String) -> Result[Unit, FsErr] uses fire
    /// 移动或者改名。新的位置已经有东西时是 `exists`，不会盖掉。
    /// path: 原来的路径
    /// to: 新的路径，也在这个文件夹里
    fn rename(path: String, to: String) -> Result[Unit, FsErr] uses fire
    /// 放进回收站，文件夹连同里面的一起。
    /// path: 路径
    fn remove(path: String) -> Result[Unit, FsErr] uses fire
}

/// 路径的最后一段，例如 `2025/海边.jpg` 的 `海边.jpg`。
pub fn (e: Entry) name() -> String {
    const parts = e.path.split("/")
    return parts.get(parts.len() - 1).unwrap_or("")
}

/// 扩展名，小写，不带点，例如 `jpg`；没有就是空的。
pub fn (e: Entry) extension() -> String {
    const parts = e.name().split(".")
    if parts.len() < 2 or e.is_folder {
        return ""
    }
    return parts.get(parts.len() - 1).unwrap_or("").lower()
}

/// 把两段路径接起来，前面是空的时就是后面那段。
/// folder: 前面的，例如 `2025`
/// name: 后面的，例如 `海边.jpg`
pub fn join(folder: String, name: String) -> String {
    if folder.is_empty() {
        return name
    }
    return "\{folder}/\{name}"
}
