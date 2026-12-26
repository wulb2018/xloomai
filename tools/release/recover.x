use std.slots

/// Inspect one persisted synthetic snapshot after a process boundary.
strand Recover @1 {
    /// Evaluate ten independent observations without a launcher or installation.
    /// state: Reopened two-slot state.
    tool decisions(state: slots.State) -> List[slots.Next] {
        const p = state.proposal
        var facts = slots.Evidence {
            approval: some(p),
            trusted: true,
            consistent: true,
            health: slots.Health.passed,
            failed: false,
        }
        var result: List[slots.Next] = []
        result.push(state.next(expected: p, evidence: facts, rollback: false))
        result.push(state.next(expected: p, evidence: facts, rollback: true))
        set facts.failed = true
        result.push(state.next(expected: p, evidence: facts, rollback: false))
        set facts.failed = false
        set facts.health = slots.Health.pending
        result.push(state.next(expected: p, evidence: facts, rollback: false))
        set facts.health = slots.Health.failed
        result.push(state.next(expected: p, evidence: facts, rollback: false))
        set facts.health = slots.Health.passed
        set facts.approval = none
        result.push(state.next(expected: p, evidence: facts, rollback: false))
        set facts.approval = some(p)
        set facts.trusted = false
        result.push(state.next(expected: p, evidence: facts, rollback: false))
        set facts.trusted = true
        set facts.consistent = false
        result.push(state.next(expected: p, evidence: facts, rollback: false))
        set facts.consistent = true
        var changed = p
        set changed.operation = "different"
        result.push(state.next(expected: changed, evidence: facts, rollback: false))
        var damaged = state
        set damaged.revision = 0
        result.push(damaged.next(expected: p, evidence: facts, rollback: false))
        return result
    }
}
