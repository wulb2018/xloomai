use snapshotdb
use flatpack
use netstring
use packbits

/// 四个扩展包的离线入口。只处理调用方传入的值。
strand Toolbox @1 {
    /// 将二进制消息编码为一帧。
    tool frame(data: Bytes) -> Result[Bytes, netstring.Problem] {
        return netstring.encode(data)
    }

    /// 从输入中读取一帧并返回下一帧的起点。
    tool read(data: Bytes, start: I64, budget: I64) -> Result[netstring.Frame, netstring.Problem] {
        return netstring.read(data: data, start: start, limit: budget)
    }

    /// 压缩一段字节。
    tool compress(data: Bytes) -> Result[Bytes, packbits.Problem] {
        return packbits.encode(data)
    }

    /// 限制展开后的字节数。
    tool expand(data: Bytes, budget: I64) -> Result[Bytes, packbits.Problem] {
        return packbits.decode(data: data, limit: budget)
    }

    /// 把普通文件打包到内存。
    tool archive(files: List[flatpack.File]) -> Result[Bytes, flatpack.Problem] {
        return flatpack.pack(files)
    }

    /// 先校验整包，再交付文件。
    tool inspect(data: Bytes, budget: I64) -> Result[List[flatpack.File], flatpack.Problem] {
        return flatpack.unpack(data: data, limit: budget)
    }

    /// 创建空库。
    tool create() -> Result[Bytes, snapshotdb.Problem] {
        return snapshotdb.create()
    }

    /// 只检查旧库并返回新副本。
    tool convert(image: Bytes) -> Result[Bytes, snapshotdb.Problem] {
        return snapshotdb.upgrade_v1(image)
    }

    /// 查看版本和行。
    tool snapshot(image: Bytes) -> Result[snapshotdb.Snapshot, snapshotdb.Problem] {
        return snapshotdb.open(image)
    }

    /// 序号匹配时生成更新后的副本。
    tool commit(
        image: Bytes,
        expected: I64,
        changes: List[snapshotdb.Change],
    ) -> Result[Bytes, snapshotdb.Problem] {
        return snapshotdb.commit(image: image, expected: expected, changes: changes)
    }
}
