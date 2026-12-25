use std.system

/// Read a private sample through the public interface.
strand Meter @1 {
    need files: system.Readers@1

    /// Read from the same object until it shrinks or until cancellation.
    /// follow: Keep waiting for a short read.
    tool probe(follow: Bool) -> Result[I64, system.SystemErr] {
        resource file = files.open("input")?
        const first = files.read(id: file, len: 2)?
        var size = first.data.len()
        if follow {
            files.set_position(id: file, start: 2)?
        }
        while follow and size == 2 {
            const part = files.read_at(id: file, start: 0, len: 2)?
            set size = part.data.len()
        }
        const position = files.position(file)?
        files.close(file)
        return ok((position * 10) + size)
    }
}
