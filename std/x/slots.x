use std.system

/// 稳定启动器管理两个槽，不允许应用提供任意安装路径。
pub choice Slot {
    a
    b
}

/// 一次升级的完整用户确认对象。
pub record Proposal {
    operation: String
    product: String
    previous: Slot
    candidate: Slot
    from_version: String
    to_version: String
    digest: Bytes
    permissions: Bytes
    config: I64
}

/// 持久记录的阶段。迁移只操作备份的副本。
pub choice Phase {
    offered
    confirmed
    staged
    saved
    migrated
    activated
    healthy
    committed
    restored
}

/// 由启动器独立读取的真实状态。
pub record State {
    proposal: Proposal
    revision: I64
    phase: Phase
    active: Slot
    config: I64
    snapshot: Option[I64]
    staged_config: Option[I64]
}

/// 观察证据由宿主重新读取，不能从页面传入。
pub record Evidence {
    approval: Option[Proposal]
    trusted: Bool
    consistent: Bool
    health: Health
    failed: Bool
}

/// 健康核验结果只属于本次启动。
pub choice Health {
    pending
    passed
    failed
}

/// 待启动器执行的单步动作。
pub choice Next {
    prompt
    confirm
    stage
    backup
    convert
    switch_slot
    probe
    mark_healthy
    commit
    restore
    discard
    finished
    inspect
}

/// 检查活动槽与配置是否来自同一提交。
pub fn (s: State) valid() -> Bool {
    const p = s.proposal
    if p.operation.trim().is_empty() or p.product.trim().is_empty() or p.previous == p.candidate or s.revision <= 0 {
        return false
    }
    if p.from_version.trim().is_empty() or p.to_version.trim().is_empty() or p.from_version == p.to_version {
        return false
    }
    if p.digest.len() != 32 or p.permissions.len() != 32 or p.config <= 0 {
        return false
    }
    const prior = s.active == p.previous and s.config == p.config
    if s.phase == Phase.saved {
        return prior and s.snapshot == some(p.config) and s.staged_config.is_none()
    }
    if s.phase == Phase.offered or s.phase == Phase.confirmed or s.phase == Phase.staged or s.phase == Phase.restored {
        return prior and s.snapshot.is_none() and s.staged_config.is_none()
    }
    const fresh = s.staged_config else {
        return false
    }
    if fresh <= p.config or s.snapshot != some(p.config) {
        return false
    }
    if s.phase == Phase.migrated {
        return prior
    }
    return s.active == p.candidate and s.config == fresh
}

/// 故障优先于正向切换，冲突时先核查，不自动重复执行。
pub fn (s: State) next(expected: Proposal, evidence: Evidence, rollback: Bool) -> Next {
    if not evidence.consistent or not s.valid() or s.proposal != expected {
        return Next.inspect
    }
    if s.phase == Phase.restored {
        return Next.finished
    }
    if s.phase == Phase.committed {
        if rollback {
            return Next.restore
        }
        return Next.finished
    }
    const approved = evidence.approval == some(expected)
    if s.phase == Phase.offered and not rollback and not evidence.failed and evidence.trusted and not approved {
        return Next.prompt
    }
    if rollback or evidence.failed or not evidence.trusted or not approved {
        if s.active == expected.candidate {
            return Next.restore
        }
        return Next.discard
    }
    return match s.phase {
        offered => Next.confirm
        confirmed => Next.stage
        staged => Next.backup
        saved => Next.convert
        migrated => Next.switch_slot
        activated => {
            return match evidence.health {
                pending => Next.probe
                passed => Next.mark_healthy
                failed => Next.restore
            }
        }
        healthy => {
            if evidence.health != Health.passed {
                return Next.restore
            }
            return Next.commit
        }
        _ => Next.inspect
    }
}

/// 一次观测和一个带前置版本的动作。不得由网页自行签发确认。
pub interface Launcher @1 {
    fn read(operation: String) -> Result[State, system.SystemErr]
    fn evidence(proposal: Proposal, revision: I64) -> Result[Evidence, system.SystemErr]
    fn advance(
        proposal: Proposal,
        revision: I64,
        action: Next,
    ) -> Result[State, system.SystemErr] uses fire
}

/// 复核一次提交返回的版本、目标阶段和既有快照。
pub fn (s: State) accepts(action: Next, updated: State) -> Bool {
    if not s.valid() or not updated.valid() or updated.proposal != s.proposal or updated.revision <= s.revision {
        return false
    }
    if action != Next.restore and s.staged_config.is_some() and action != Next.discard and s.staged_config != updated.staged_config {
        return false
    }
    const phase = updated.phase
    return match action {
        confirm => s.phase == Phase.offered and phase == Phase.confirmed
        stage => s.phase == Phase.confirmed and phase == Phase.staged
        backup => s.phase == Phase.staged and phase == Phase.saved
        convert => s.phase == Phase.saved and phase == Phase.migrated
        switch_slot => s.phase == Phase.migrated and phase == Phase.activated
        mark_healthy => s.phase == Phase.activated and phase == Phase.healthy
        commit => s.phase == Phase.healthy and phase == Phase.committed
        restore => s.active == s.proposal.candidate and phase == Phase.restored
        discard => s.active == s.proposal.previous and s.phase != Phase.restored and phase == Phase.restored
        _ => false
    }
}
