use std.system
use std.time

/// 将文字送到标准输出。重定向时只写入数据行。
strand Console @1 {
    need console: system.Console@1
    need clock: system.Clock@1

    /// 等待 10 毫秒后输出固定提示，返回实际写入字节数。
    tool announce() -> Result[I64, system.SystemErr] uses fire {
        const at = time.deadline(start: clock.tick(), delay: 10ms) else {
            return err(system.SystemErr {
                operation: "clock.deadline",
                origin: system.Origin.library,
                kind: system.ErrorKind.invalid_length,
                raw: system.RawCode.absent,
                progress: system.Progress.not_applicable,
                outcome_known: true,
                retry: system.Retry.no,
            })
        }
        clock.sleep_until(at)?
        const target = system.Standard.output
        const info = console.info(target)?
        const interactive = match info {
            terminal(_, _) => true
            redirected => false
        }
        var parts: List[Bytes] = []
        if interactive {
            parts.push("Ready: ".bytes())
        }
        parts.push("X".bytes())
        parts.push("\n".bytes())
        const written = fire console.write(stream: target, parts: parts)
            compensate none
        return written
    }
}
