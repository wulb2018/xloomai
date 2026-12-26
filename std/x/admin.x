use std.system

/// 宿主选择的只读视图。没有任意路径、命令或查询表达式。
pub choice Source {
    service
    process
    registry
    known_folder
    event_log
    counter
    xdg
    proc
    sysfs
    journal
    cgroup
}

/// 绑定授权对象及代际，不能通过构造此值取得权限。
pub record Target {
    source: Source
    object: I64
    generation: I64
}

/// 服务和进程的观测状态。
pub choice Status {
    starting
    running
    stopping
    stopped
    failed
    unknown
}

/// 资源边界。未知不视为无限。
pub choice Limit {
    unknown
    unlimited
    finite(amount: I64)
}

/// 合并同一计量单位的上界。已知零值不能再缩小。
pub fn (outer: Limit) intersect(inner: Limit) -> Option[Limit] {
    var lowest: Option[I64] = none
    var uncertain = false
    for limit in [outer, inner] {
        match limit {
            unknown => {
                set uncertain = true
            }
            unlimited => {}
            finite(n) => {
                if n < 0 {
                    return none
                }
                if n <= lowest.unwrap_or(n) {
                    set lowest = some(n)
                }
            }
        }
    }
    if uncertain and lowest != some(0) {
        return some(Limit.unknown)
    }
    return match lowest {
        some(n) => some(Limit.finite(n))
        none => some(Limit.unlimited)
    }
}

/// 资源用量和各层有效边界，内存以字节计，CPU 以千分之一核计。
pub record Sample {
    target: Target
    account: I64
    status: Status
    memory_bytes: Option[I64]
    memory_limit: Limit
    cpu_millis: Limit
    processes: Option[I64]
    process_limit: Limit
}

/// 检查缺测、零值及边界。用量可因刚收紧上限而暂时超限。
pub fn (sample: Sample) valid() -> Bool {
    if sample.target.object <= 0 or sample.target.generation <= 0 or sample.account <= 0 or sample.memory_bytes.unwrap_or(
        0,
    ) < 0 or sample.processes.unwrap_or(0) < 0 {
        return false
    }
    for cap in [sample.memory_limit, sample.cpu_millis, sample.process_limit] {
        if cap.intersect(Limit.unlimited).is_none() {
            return false
        }
    }
    return true
}

/// 诊断只含许可的操作类别，不能附带请求体或环境变量。
pub choice Activity {
    startup
    shutdown
    access
    quota
    update
    crash
}

/// 有序事件。关联号由提供方分配，位置编号由受信符号表解析。
pub record Event {
    sequence: I64
    trace: I64
    location: Option[I64]
    activity: Activity
    code: Option[I64]
}

/// 采样时重新绑定真实来源与代际。
pub record Batch {
    target: Target
    events: List[Event]
}

/// 事件游标。遇到缺口由调用方决定是否重取快照。
pub record Cursor {
    target: Target
    through: I64
}

/// 最多 128 条，整批核对后才推进。
pub fn (var cursor: Cursor) accept(target: Target, events: List[Event]) -> Bool {
    if cursor.target != target or target.object <= 0 or target.generation <= 0 or cursor.through < 0 or events.len() > 128 {
        return false
    }
    var last = cursor.through
    for item in events {
        if last == 9223372036854775807 or item.sequence != last + 1 or item.trace <= 0 or item.location.unwrap_or(
            1,
        ) <= 0 {
            return false
        }
        set last = item.sequence
    }
    set cursor.through = last
    return true
}

/// 操作系统配置、权限、属性或服务版本。编号在当前授权范围内解释。
pub choice Value {
    setting(data: Bytes)
    permission(profile: I64)
    attribute(flags: I64)
    version(release: I64)
}

/// 特定授权对象的只读状态，revision 是该对象的变更序号。
pub record State {
    target: Target
    revision: I64
    value: Value
}

/// 申请必须同时绑定快照、操作号和期望结果。撤销还需原操作号。
pub record Change {
    operation: I64
    before: State
    desired: Value
    undo_of: Option[I64]
}

fn kind(value: Value) -> I64 {
    match value {
        setting(data) => {
            if data.len() > 65536 {
                return 0
            }
            return 1
        }
        permission(n) => {
            if n <= 0 {
                return 0
            }
            return 2
        }
        attribute(n) => {
            if n < 0 {
                return 0
            }
            return 3
        }
        version(n) => {
            if n <= 0 {
                return 0
            }
            return 4
        }
    }
}

/// 纯值预检。授权、前置版本和撤销历史仍由宿主独立核实。
pub fn (change: Change) valid() -> Bool {
    const old = change.before
    const previous = change.undo_of.unwrap_or(0)
    if change.operation <= 0 or previous == change.operation or (
        change.undo_of.is_some()
        and previous <= 0
    ) or old.target.object <= 0 or old.target.generation <= 0 or old.revision < 0 or old.revision == 9223372036854775807 {
        return false
    }
    const tag = kind(change.desired)
    if tag == 0 or tag != kind(old.value) or old.value == change.desired {
        return false
    }
    return match old.target.source {
        service => tag != 3
        registry => tag == 1 or tag == 2
        xdg => tag != 4
        known_folder => tag == 2 or tag == 3
        _ => false
    }
}

/// 变更后核对同一目标的独立回读结果。
pub fn (change: Change) verified(current: State) -> Bool {
    return change.valid() and current.target == change.before.target and current.revision == change.before.revision + 1 and current.value == change.desired
}

/// 只为尚未发生后续修改的原始操作生成撤销请求。
pub fn (change: Change) reversal(current: State, operation: I64) -> Option[Change] {
    if change.undo_of.is_some() or not change.verified(current) {
        return none
    }
    const reverse = Change {
        operation: operation,
        before: current,
        desired: change.before.value,
        undo_of: some(change.operation),
    }
    if not reverse.valid() {
        return none
    }
    return some(reverse)
}

/// 只读授权，不派生变更能力。返回值必须已按范围过滤、脱敏。
pub interface Inspector @1 {
    fn sample() -> Result[Sample, system.SystemErr]
    fn events(cursor: Cursor, limit: I64) -> Result[Batch, system.SystemErr]
    fn read() -> Result[State, system.SystemErr]
}

/// 另外放行的写入能力。操作号按授权主体去重，核对未决记录不得重发。
pub interface Maintenance @1 {
    fn commit(change: Change) -> Result[Unit, system.SystemErr] uses fire
    fn receipt(operation: I64) -> Result[Option[Change], system.SystemErr]
}

/// 独立授权的诊断采集，只返回宿主管理的脱敏报告编号。
pub interface Diagnostics @1 {
    fn collect(
        target: Target,
        trace: I64,
        max_bytes: I64,
    ) -> Result[I64, system.SystemErr] uses fire
}
