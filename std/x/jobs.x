use std.os
use std.system

/// 一次任务意图。operation 在任务作用域内稳定，重连不能另起编号。
pub record Intent {
    task: String
    operation: String
    request: os.Spawn
    lifetime: Lifetime
}

/// 前台不注册系统服务。后台模式须另外明确放行。
pub choice Lifetime {
    foreground
    supervised
}

/// 由监督者签发，进程号不参与判断。
pub record Lease {
    caller: Bytes
    supervisor: Bytes
    generation: I64
    task: String
    operation: String
}

/// 同一任务的首次申请、重连或冲突。
pub choice Claim {
    granted(lease: Lease)
    existing(lease: Lease)
    busy
    conflict
}

/// 只有明确从未启动的登记状态允许首次启动。
pub choice Phase {
    reserved
    starting
    running
    uncertain
    completed(result: os.Completion)
}

/// 用户端持久游标，序号零代表尚未接收事件。
pub record Progress {
    lease: Lease
    sequence: I64
    phase: Phase
    acknowledged: Bool
}

/// 有序的状态和输出。一次最多交付一个通道的片段。
pub record Update {
    lease: Lease
    sequence: I64
    phase: Phase
    channel: Option[os.Channel]
    payload: Bytes
}

/// 不确定时核对，不自动重新运行。
pub choice Recovery {
    start_once
    reconnect
    verify
    deliver
    done
}

/// 确认登记与意图相符。调用方只能校验一致性，真正的身份由宿主核验。
pub fn (lease: Lease) matches(intent: Intent) -> Bool {
    if not lease.valid() {
        return false
    }
    return lease.task == intent.task and lease.operation == intent.operation
}

fn (lease: Lease) valid() -> Bool {
    if lease.caller.len() == 0 or lease.supervisor.len() == 0 or lease.generation <= 0 {
        return false
    }
    return not lease.task.trim().is_empty() and not lease.operation.trim().is_empty()
}

/// 由可信监督者重新取得同一登记后计算恢复动作。
pub fn (p: Progress) recover(intent: Intent, current: Lease) -> Recovery {
    if p.lease != current or not current.matches(intent) or p.sequence < 0 {
        return Recovery.verify
    }
    match p.phase {
        completed(_) => {
            if p.sequence == 0 {
                return Recovery.verify
            }
            if p.acknowledged {
                return Recovery.done
            }
            return Recovery.deliver
        }
        reserved => {
            if p.sequence == 0 and not p.acknowledged {
                return Recovery.start_once
            }
        }
        running => {
            if p.sequence > 0 and not p.acknowledged and intent.lifetime == Lifetime.supervised {
                return Recovery.reconnect
            }
        }
        _ => {}
    }
    return Recovery.verify
}

/// 只提交连续事件，不重放已确认的片段。终态后不接受新事件。
pub fn (var p: Progress) accept(event: Update) -> Bool {
    if not p.lease.valid() or p.acknowledged or p.lease != event.lease or p.sequence < 0 or p.sequence == 9223372036854775807 {
        return false
    }
    if event.sequence != p.sequence + 1 or event.payload.len() > 4194304 {
        return false
    }
    if event.channel.is_none() != (event.payload.len() == 0) {
        return false
    }
    match p.phase {
        completed(_) => {
            return false
        }
        reserved => {
            if p.sequence != 0 {
                return false
            }
        }
        _ => {
            if p.sequence == 0 {
                return false
            }
        }
    }
    match event.phase {
        reserved => {
            return false
        }
        starting => {
            if p.phase != Phase.reserved or event.channel.is_some() {
                return false
            }
        }
        _ => {}
    }
    set p.phase = event.phase
    set p.sequence = event.sequence
    return true
}

/// 仅在本地终态和业务结果同时落盘后标记确认。
pub fn (var p: Progress) confirm(lease: Lease, sequence: I64) -> Bool {
    if not lease.valid() or p.lease != lease or p.sequence != sequence or sequence <= 0 or p.acknowledged {
        return false
    }
    match p.phase {
        completed(_) => {
            set p.acknowledged = true
            return true
        }
        _ => {
            return false
        }
    }
}

/// 按 UTC 毫秒的固定间隔。与日历时区规则分别处理。
pub record Schedule {
    origin_ms: I64
    interval_ms: I64
    policy: Missed
}

/// 只执行最新到期项、跳过历史项，或从最早未完成项开始有界补跑。
pub choice Missed {
    latest
    skip
    bounded(limit: I64)
}

/// 返回本批执行的槽号和处理成功后才可保存的水位。
pub record Batch {
    slots: List[I64]
    through: I64
}

/// 初始水位为 -1。时间倒退不降低水位。每次最多补跑 64 项。
pub fn (s: Schedule) due(now_ms: I64, through: I64) -> Option[Batch] {
    if s.origin_ms < 0 or s.interval_ms <= 0 or now_ms < 0 or through < -1 {
        return none
    }
    var limit = 1
    match s.policy {
        bounded(n) => {
            if n < 1 or n > 64 {
                return none
            }
            set limit = n
        }
        _ => {}
    }
    var slots: List[I64] = []
    if now_ms < s.origin_ms {
        return some(Batch { slots: slots, through: through })
    }
    const elapsed = now_ms - s.origin_ms
    const latest_slot = elapsed / s.interval_ms
    if latest_slot <= through {
        return some(Batch { slots: slots, through: through })
    }
    var watermark = latest_slot
    match s.policy {
        latest => {
            slots.push(latest_slot)
        }
        skip => {
            if elapsed % s.interval_ms == 0 {
                slots.push(latest_slot)
            }
        }
        bounded(_) => {
            set watermark = through
            while watermark < latest_slot and slots.len() < limit {
                set watermark = watermark + 1
                slots.push(watermark)
            }
        }
    }
    return some(Batch { slots: slots, through: watermark })
}

/// 同一宿主键绑定固定程序。申请和启动分开，重复提交同一登记不会重复启动。
pub interface Supervisor @1 {
    fn claim(intent: Intent) -> Result[Claim, system.SystemErr] uses fire
    fn start(lease: Lease) -> Result[Unit, system.ProcessFailure] uses fire
    fn inspect(lease: Lease) -> Result[Progress, system.SystemErr]
    fn next(
        lease: Lease,
        sequence: I64,
        timeout_ms: I64,
    ) -> Result[Option[Update], system.SystemErr]
    fn acknowledge(lease: Lease, sequence: I64) -> Result[Unit, system.SystemErr] uses fire
    fn stop(lease: Lease) -> Result[Unit, system.SystemErr] uses fire
}

/// 同一可信调用方和任务名下的登记处理，不承担持久化或加锁。
pub choice Admission {
    reserve
    reuse
    busy
    conflict
}

/// 在监督者的原子登记区间内判断。已结束操作另须查询历史回执。
pub fn (current: Intent) admit(incoming: Intent, previous_done: Bool) -> Admission {
    if current.task != incoming.task or current.task.trim().is_empty() {
        return Admission.conflict
    }
    if current.operation.trim().is_empty() or incoming.operation.trim().is_empty() {
        return Admission.conflict
    }
    if current.operation == incoming.operation {
        if current == incoming {
            return Admission.reuse
        }
        return Admission.conflict
    }
    if previous_done {
        return Admission.reserve
    }
    return Admission.busy
}

/// 同一单调域内的重连预算。到达上限后必须由用户恢复。
pub record Budget {
    failures: I64
    earliest_ms: I64
}

/// 最多五次重连，间隔依次为一、二、四、八、十六秒，不允许自动重新启动任务。
pub fn (b: Budget) backoff(now_ms: I64) -> Option[Budget] {
    if b.failures < 0 or b.failures >= 5 or b.earliest_ms < 0 or now_ms < b.earliest_ms {
        return none
    }
    const delay = [1000, 2000, 4000, 8000, 16000]
    const delta = delay[b.failures]
    if now_ms > 9223372036854775807 - delta {
        return none
    }
    return some(Budget { failures: b.failures + 1, earliest_ms: now_ms + delta })
}
