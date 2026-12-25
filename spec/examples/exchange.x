use std.os
use std.system

/// 只发送一次，短写或输入关闭失败时不重发。
pub choice Reply {
    finished(result: os.Completion, out: os.PipeRead, diagnostic: os.PipeRead)
    failed(cause: system.SystemErr)
    short_write(count: I64)
    wait_expired
}

/// 使用固定的已授权过滤器。提供方同时读取两路输出。
strand Exchange @1 {
    need sessions: os.Sessions@1

    /// 送入一段数据，关闭输入，等待终态，再分别取一个输出块。
    /// data: 最多 4096 字节
    tool exchange(data: Bytes len 0..=4096) -> Result[Reply, system.ProcessFailure] uses fire {
        const request = os.Spawn {
            args: [],
            environment: [],
            directory_key: none,
            transport: os.Transport.pipes,
            containment: os.Containment.strict_tree,
            limit: 5s,
            capacity: 4096,
        }
        resource child = fire sessions.open(request)?
            compensate none
        const sent = fire sessions.write(id: child, data: data)
            compensate none
        const n = sent else |e| {
            sessions.close(child)
            return ok(Reply.failed(e))
        }
        if n != data.len() {
            sessions.close(child)
            return ok(Reply.short_write(n))
        }
        const ended = fire sessions.close_input(child)
            compensate none
        match ended {
            err(e) => {
                sessions.close(child)
                return ok(Reply.failed(e))
            }
            ok(_) => {}
        }
        const joined = sessions.join(id: child, timeout_ms: 6000) else |e| {
            sessions.close(child)
            return ok(Reply.failed(e))
        }
        const done = joined else {
            sessions.close(child)
            return ok(Reply.wait_expired)
        }
        const out = sessions.read(
            id: child,
            channel: os.Channel.stdout,
            len: 4096,
            timeout_ms: 0,
        ) else |e| {
            sessions.close(child)
            return ok(Reply.failed(e))
        }
        const diagnostic = sessions.read(
            id: child,
            channel: os.Channel.stderr,
            len: 4096,
            timeout_ms: 0,
        ) else |e| {
            sessions.close(child)
            return ok(Reply.failed(e))
        }
        sessions.close(child)
        return ok(Reply.finished(result: done, out: out, diagnostic: diagnostic))
    }
}
