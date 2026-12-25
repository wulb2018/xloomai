use std.jobs
use std.os
use std.system

/// 请求被拒、输入冲突与底层失败分开。
pub choice Problem {
    invalid_operation
    unavailable
    busy
    conflict
    invalid(why: os.ScanError)
    host(cause: system.SystemErr)
    launch(cause: system.ProcessFailure)
}

/// 一个工作目录、一个固定程序和一项未完成操作。
strand Assistant @1 {
    need workspace: os.Changes@1
    need supervisor: jobs.Supervisor@1

    keep baseline: Option[os.Listing] = none
    keep cursor: Option[jobs.Progress] = none
    keep pending: Option[jobs.Update] = none

    /// 取得一次快照差异。首轮列出全部当前项。仅空闲且没有变化时返回 none。
    tool scan() -> Result[Option[os.Delta], Problem] {
        const previous = baseline
        const observed = observe() else |e| {
            return err(Problem.host(e))
        }
        if previous != baseline {
            return err(Problem.busy)
        }
        var old = observed
        set old.entries = []
        const prior = previous.unwrap_or(old)
        const delta = prior.compare(observed) else |e| {
            return err(Problem.invalid(e))
        }
        if delta.conflicts.len() == 0 {
            set baseline = copy(some(observed))
        }
        if previous.is_some() and delta.added.len() == 0 and delta.modified.len() == 0 and delta.missing.len() == 0 and delta.conflicts.len() == 0 {
            return ok(none)
        }
        return ok(some(delta))
    }

    fn observe() -> Result[os.Listing, system.SystemErr] {
        resource w = workspace.open(path: os.Relative { names: [] }, capacity: 256)?
        const initial = workspace.snapshot(w)?
        if baseline.is_none() or not initial.complete {
            workspace.close(w)
            return ok(initial)
        }
        var p = os.Pending { sequence: initial.sequence, first_ms: none, last_ms: none }
        var delay = 500
        var remaining = 256
        var minimum = initial.sequence
        while remaining > 0 {
            set remaining = remaining - 1
            const event = workspace.next(id: w, timeout_ms: delay)?
            match event {
                changed(n, _) => {
                    if n > minimum {
                        set minimum = n
                    }
                }
                _ => {}
            }
            const now = workspace.now_ms(w)?
            match p.decide(hint: event, now_ms: now) {
                delay(until, state) => {
                    set p = state
                    set delay = until - now
                }
                idle => {
                    workspace.close(w)
                    return ok(initial)
                }
                rescan => {
                    break
                }
                _ => {
                    workspace.close(w)
                    return err(interrupted())
                }
            }
        }
        const fresh = workspace.snapshot(w)?
        workspace.close(w)
        if fresh.epoch != initial.epoch or fresh.root != initial.root or fresh.sequence < minimum {
            return err(interrupted())
        }
        return ok(fresh)
    }

    /// 只接受操作号。命令、参数、目录与监督者由部署者固定。
    /// operation: 本次业务操作的稳定编号，重试必须相同
    tool launch(operation: String) -> Result[jobs.Lease, Problem] uses fire {
        if operation.trim().is_empty() {
            return err(Problem.invalid_operation)
        }
        match cursor {
            some(prior) => {
                if not prior.acknowledged and prior.lease.operation != operation {
                    return err(Problem.busy)
                }
            }
            none => {}
        }
        const intent = request(operation)
        const claimed = fire supervisor.claim(intent)
            compensate none
        const claim = claimed else |e| {
            return err(Problem.host(e))
        }
        const lease = match claim {
            granted(item) => item
            existing(item) => item
            busy => {
                return err(Problem.busy)
            }
            conflict => {
                return err(Problem.conflict)
            }
        }
        if not lease.matches(intent) {
            return err(Problem.conflict)
        }
        const known = supervisor.inspect(lease) else |e| {
            return err(Problem.host(e))
        }
        if known.lease != lease {
            return err(Problem.conflict)
        }
        match cursor {
            some(old) => {
                if old.lease != lease and not old.acknowledged {
                    return err(Problem.busy)
                }
            }
            none => {}
        }
        const action = known.recover(intent: intent, current: lease)
        if action == jobs.Recovery.verify {
            return err(Problem.conflict)
        }
        if pending.is_some() or action == jobs.Recovery.done {
            return ok(lease)
        }
        const empty = jobs.Progress {
            lease: lease,
            sequence: 0,
            phase: jobs.Phase.reserved,
            acknowledged: false,
        }
        if cursor.is_none() or cursor.unwrap_or(empty).lease != lease {
            set cursor = copy(some(empty))
        }
        if action == jobs.Recovery.start_once {
            if cursor != some(empty) {
                return err(Problem.conflict)
            }
            const started = fire supervisor.start(lease)
                compensate none
            match started {
                err(e) => {
                    return err(Problem.launch(e))
                }
                ok(_) => {}
            }
        }
        return ok(lease)
    }

    /// 每次取一个有序事件。尚未确认时重复返回同一条。
    tool poll() -> Result[Option[jobs.Update], Problem] {
        const mark = cursor else {
            return err(Problem.unavailable)
        }
        if mark.acknowledged {
            return ok(none)
        }
        const known = supervisor.inspect(mark.lease) else |e| {
            return err(Problem.host(e))
        }
        if cursor != some(mark) or known.lease != mark.lease or known.sequence < mark.sequence {
            return err(Problem.conflict)
        }
        match pending {
            some(saved) => {
                if saved.lease != known.lease or saved.sequence > known.sequence {
                    return err(Problem.conflict)
                }
                return ok(some(saved))
            }
            none => {}
        }
        const incoming = supervisor.next(
            lease: mark.lease,
            sequence: mark.sequence,
            timeout_ms: 500,
        ) else |e| {
            return err(Problem.host(e))
        }
        if cursor != some(mark) or pending.is_some() {
            return err(Problem.busy)
        }
        const event = incoming else {
            return ok(none)
        }
        var next = mark
        if not next.accept(event) {
            return err(Problem.conflict)
        }
        set pending = copy(some(event))
        return ok(pending)
    }

    /// 消费方按登记和序号持久保存后确认。只在终态发送远端回执。
    /// lease: 已收到的任务登记
    /// sequence: 已收到的连续事件序号
    tool acknowledge(lease: jobs.Lease, sequence: I64) -> Result[Bool, Problem] uses fire {
        const event = pending else {
            return ok(false)
        }
        if event.lease != lease or event.sequence != sequence {
            return ok(false)
        }
        match event.phase {
            completed(_) => {
                const ack = fire supervisor.acknowledge(lease: lease, sequence: sequence)
                    compensate none
                match ack {
                    err(e) => {
                        return err(Problem.host(e))
                    }
                    ok(_) => {}
                }
            }
            _ => {}
        }
        if pending != some(event) {
            return ok(false)
        }
        return ok(advance(event))
    }

    fn advance(event: jobs.Update) -> Bool {
        const prior = cursor else {
            return false
        }
        var next = prior
        if not next.accept(event) {
            return false
        }
        match event.phase {
            completed(_) => {
                if not next.confirm(lease: event.lease, sequence: event.sequence) {
                    return false
                }
            }
            _ => {}
        }
        set cursor = copy(some(next))
        set pending = none
        return true
    }

    /// 换线或重启后以原登记查询进度，绝不在此工具中启动程序。
    tool resume() -> Result[jobs.Progress, Problem] {
        const local = cursor else {
            return err(Problem.unavailable)
        }
        const live = supervisor.inspect(local.lease) else |e| {
            return err(Problem.host(e))
        }
        if cursor != some(local) or live.lease != local.lease or live.sequence < local.sequence {
            return err(Problem.conflict)
        }
        return ok(live)
    }

    /// 只停止当前持有的登记，后续仍可领取终态。
    /// lease: 启动时得到的完整登记
    tool cancel(lease: jobs.Lease) -> Result[Bool, Problem] uses fire {
        const active = cursor else {
            return ok(false)
        }
        if active.lease != lease or active.acknowledged {
            return ok(false)
        }
        const stopped = fire supervisor.stop(lease)
            compensate none
        return match stopped {
            err(e) => err(Problem.host(e))
            ok(_) => ok(true)
        }
    }
}

fn request(operation: String) -> jobs.Intent {
    const program = os.Spawn {
        args: [],
        environment: [],
        directory_key: some("workspace"),
        transport: os.Transport.pipes,
        containment: os.Containment.strict_tree,
        limit: 5min,
        capacity: 65536,
    }
    return jobs.Intent {
        task: "workspace",
        operation: operation,
        request: program,
        lifetime: jobs.Lifetime.supervised,
    }
}

fn interrupted() -> system.SystemErr {
    return system.SystemErr {
        operation: "workspace.observe",
        origin: system.Origin.library,
        kind: system.ErrorKind.cancelled,
        raw: system.RawCode.absent,
        progress: system.Progress.not_applicable,
        outcome_known: true,
        retry: system.Retry.no,
    }
}
