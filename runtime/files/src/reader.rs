//! 只读普通文件。只通过 Folder 的授权路径取得，不导出或克隆系统句柄。
use super::{
    At, Cause, Detail, Failure, Fault, File, Folder, PathBuf, Reason, Source, Unit, MAX_PART,
};
use std::io;

/// 两端都使用非负、有符号 64 位字节位置。一次读取的结束位置也必须可表示。
const LAST: u64 = i64::MAX as u64;

/// 持有同一次打开的文件和独立的逻辑位置。释放时关闭文件，不保存路径。
pub struct Reader {
    file: File,
    position: u64,
}

/// 一次成功读取。只有 detail.eof_observed 为真才确认本次读到了文件末尾。
pub struct ReadChunk {
    pub bytes: Vec<u8>,
    pub detail: Detail,
}

impl Folder {
    /// 从获准目录逐段打开只读普通文件。own 与 perform_detailed 一样传入宿主保护的真实路径。
    /// 读取器不跟踪运行时授权的撤销，嵌入者负责限定其寿命。
    pub fn open_reader(&self, path: &str, own: &[PathBuf]) -> Result<Reader, Detail> {
        let detail = Detail::begin("fs.open_reader", Unit::Operations, Some(1));
        // 放行根本身也可能落在宿主保护目录内。
        if own.iter().any(|p| self.root.starts_with(p)) {
            return Err(detail.failed(Cause::local(Source::Policy, Reason::Protected)));
        }
        let file = At::parse(path)
            .and_then(|at| self.work(own, detail).open(&at))
            .map_err(|Failure(_, cause)| detail.failed(cause))?;
        Ok(Reader { file, position: 0 })
    }
}

impl Reader {
    /// 下一次顺序读取的绝对字节位置。
    pub fn position(&self) -> u64 {
        self.position
    }

    /// 可定位到文件末尾之后。只设置逻辑位置，不访问文件或改变长度。
    pub fn set_position(&mut self, position: u64) -> Result<(), Detail> {
        if position > LAST {
            let d = Detail::begin("fs.reader.set_position", Unit::Operations, Some(1));
            return Err(d.failed(Cause::local(Source::Library, Reason::InvalidPosition)));
        }
        self.position = position;
        Ok(())
    }

    /// 最多读取 MAX_PART 字节。仅成功时按交付的字节数推进，失败保持调用前的位置。
    pub fn read(&mut self, capacity: u64) -> Result<ReadChunk, Detail> {
        let chunk = self.chunk("fs.reader.read", self.position, capacity)?;
        self.position += chunk.bytes.len() as u64;
        Ok(chunk)
    }

    /// 从给定的绝对位置读取，不改变顺序位置。与 read 互斥。
    pub fn read_at(&mut self, position: u64, capacity: u64) -> Result<ReadChunk, Detail> {
        self.chunk("fs.reader.read_at", position, capacity)
    }

    /// 消耗读取器，和离开作用域时的析构相同。
    pub fn close(self) {
        drop(self);
    }

    fn chunk(
        &mut self,
        operation: &'static str,
        position: u64,
        capacity: u64,
    ) -> Result<ReadChunk, Detail> {
        let mut detail = Detail::begin(operation, Unit::Bytes, Some(capacity));
        if capacity > MAX_PART {
            return Err(detail.failed(Cause::local(Source::Policy, Reason::TooLarge)));
        }
        if position.checked_add(capacity).is_none_or(|end| end > LAST) {
            return Err(detail.failed(Cause::local(Source::Library, Reason::InvalidPosition)));
        }
        let mut bytes = vec![0; capacity as usize];
        let mut filled = 0;
        while filled < bytes.len() {
            let offset = position + filled as u64;
            match read_some(&self.file, &mut bytes[filled..], offset) {
                Ok(0) => {
                    detail.eof_observed = true;
                    break;
                }
                Ok(n) => {
                    filled += n;
                    detail.completed = Some(filled as u64);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(detail.failed(Fault::from(e).cause)),
            }
        }
        bytes.truncate(filled);
        Ok(ReadChunk { bytes, detail })
    }
}

// Windows 的 seek_read 会改变系统游标。两种读取都显式传入偏移，不依赖或恢复系统游标。
fn read_some(file: &File, bytes: &mut [u8], offset: u64) -> io::Result<usize> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        file.seek_read(bytes, offset)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.read_at(bytes, offset)
    }
}
