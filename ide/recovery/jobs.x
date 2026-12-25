/// 一个后台请求的稳定身份，进程号不参与判断。
pub record TaskKey {
    caller: String
    supervisor: String
    generation: I64
    task: String
    operation: String
}

/// 由监督进程核对身份后交付的一段连续输出。
pub record Receipt {
    key: TaskKey
    verified: Bool
    offset: I64
    data: Bytes
    terminal: Option[String]
}

/// 按任务保存最后确认的位置和一次终态。
pub record Job {
    key: TaskKey
    resident: Bool
    cursor: I64
    result: Option[String]
    delivered: Bool
}

/// 恢复动作。check_manually 不能自动重启进程。
pub choice Resume {
    stop
    check_manually
    reconnect
    deliver
    done
}

/// 只对已授权的常驻任务请求重连。可信提供方必须再次核验完整身份。
pub fn (job: Job) resume() -> Resume {
    const k = job.key
    if k.generation <= 0 or job.cursor < 0 {
        return Resume.check_manually
    }
    for part in [k.caller, k.supervisor, k.task, k.operation] {
        if part.trim().is_empty() {
            return Resume.check_manually
        }
    }
    if job.delivered {
        if job.result.is_none() {
            return Resume.check_manually
        }
        return Resume.done
    }
    if job.result.is_some() {
        return Resume.deliver
    }
    if not job.resident {
        return Resume.stop
    }
    return Resume.reconnect
}

/// 校验输出连续性。返回的数据和新游标必须一起持久化。
pub fn (var job: Job) accept(part: Receipt) -> Option[Bytes] {
    if job.resume() != Resume.reconnect or not part.verified or part.key != job.key {
        return none
    }
    if part.offset != job.cursor or part.data.len() > 9223372036854775807 - job.cursor {
        return none
    }
    if part.data.len() == 0 and part.terminal.is_none() {
        return none
    }
    set job.cursor = job.cursor + part.data.len()
    set job.result = part.terminal
    return some(part.data)
}

/// 只有调用方已按操作号持久接收后才确认。重复回执不再推进。
pub fn (var job: Job) acknowledge(key: TaskKey) -> Bool {
    if key != job.key or job.resume() != Resume.deliver {
        return false
    }
    set job.delivered = true
    return true
}
