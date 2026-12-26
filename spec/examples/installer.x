use std.slots
use std.system

/// 步进式升级。启动器自行核对受信确认与变更前置条件。
strand Installer @1 {
    need launcher: slots.Launcher@1

    /// 在权威状态上至多执行一次变更。返回本次决策。
    /// expected: 待核对的完整升级意图
    /// rollback: 明确请求撤销
    tool step(
        expected: slots.Proposal,
        rollback: Bool,
    ) -> Result[slots.Next, system.SystemErr] uses fire {
        const state = launcher.read(expected.operation)?
        if state.proposal != expected or not state.valid() {
            return ok(slots.Next.inspect)
        }
        const evidence = launcher.evidence(proposal: expected, revision: state.revision)?
        const decision = state.next(expected: expected, evidence: evidence, rollback: rollback)
        if decision == slots.Next.prompt or decision == slots.Next.inspect or decision == slots.Next.finished or decision == slots.Next.probe {
            return ok(decision)
        }
        const updated = fire launcher.advance(
            proposal: expected,
            revision: state.revision,
            action: decision,
        )?
            compensate none
        if not state.accepts(action: decision, updated: updated) {
            return ok(slots.Next.inspect)
        }
        return ok(decision)
    }
}
