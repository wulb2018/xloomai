use std.io
use std.process
use std.system

/// 每一步保留原始失败。即使输出追加失败，程序也已经执行。
pub choice FilterFailure {
    input(cause: system.SystemErr)
    too_large
    stalled
    buffer(cause: system.SystemErr)
    program(cause: system.ProcessFailure)
    rejected(status: system.ExitStatus, out_cut: Bool, err_cut: Bool)
    append(cause: system.SystemErr)
}

/// 只适用于受信的本地二进制过滤程序。输入最多 8192 字节。
strand Filter @1 {
    need source: system.Readers@1
    need transform: system.Program@1
    need sink: system.Folder@1

    fn collect() -> Result[Bytes, FilterFailure] {
        const empty = io.buffer(8192) else |e| {
            return err(FilterFailure.buffer(system.from_buffer(operation: "buffer.open", error: e)))
        }
        var buf = empty
        resource file = source.open("input.bin") else |e| {
            return err(FilterFailure.input(e))
        }
        while true {
            const chunk = source.read(id: file, len: 1024) else |e| {
                source.close(file)
                return err(FilterFailure.input(e))
            }
            if chunk.data.len() > 8192 - buf.size {
                source.close(file)
                return err(FilterFailure.too_large)
            }
            match buf.write_all(chunk.data) {
                err(e) => {
                    source.close(file)
                    return err(
                        FilterFailure.buffer(
                            system.from_buffer(operation: "buffer.write_all", error: e),
                        ),
                    )
                }
                ok(_) => {}
            }
            if chunk.eof {
                break
            }
            if chunk.data.len() == 0 {
                source.close(file)
                return err(FilterFailure.stalled)
            }
        }
        source.close(file)
        buf.finish()
        const size = buf.size
        const body = buf.read_exact(size) else |e| {
            return err(
                FilterFailure.buffer(system.from_buffer(operation: "buffer.read_exact", error: e)),
            )
        }
        return ok(body)
    }

    /// 读 input.bin，完整交给过滤程序，再将成功的完整输出追加到 result.bin 一次。
    tool filter() -> Result[I64, FilterFailure] uses fire {
        const data = collect()?
        const call = process.Call { args: [], folder: none, input: data, limit: 5s }
        const result = fire transform.run(call)
            compensate none
        const output = result else |e| {
            return err(FilterFailure.program(e))
        }
        if not output.is_ok() or output.is_cut() {
            return err(
                FilterFailure.rejected(
                    status: output.status,
                    out_cut: output.out_cut,
                    err_cut: output.err_cut,
                ),
            )
        }
        const saved = fire sink.append(path: "result.bin", data: output.out)
            compensate none
        return match saved {
            err(e) => err(FilterFailure.append(e))
            ok(_) => ok(output.out.len())
        }
    }
}
