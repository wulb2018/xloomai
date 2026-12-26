use std.slots
use std.system

/// 展示的操作和证据推导出的下一步。提案由稳定启动器持有。
pub record UpdateView {
    state: slots.State
    rollback: Bool
    action: slots.Next
}

/// 区分过期、需核查及宿主错误。
pub choice UpdateProblem {
    refresh
    inspect
    launcher(cause: system.SystemErr)
}

/// 只给可信桌面使用，独立于模型工具和预览页面。
strand Updates @1 {
    need launcher: slots.Launcher@1

    fn observe(operation: String, rollback: Bool) -> Result[UpdateView, UpdateProblem] {
        const state = launcher.read(operation) else |cause| {
            return err(UpdateProblem.launcher(cause))
        }
        if state.proposal.operation != operation or not state.valid() {
            return err(UpdateProblem.inspect)
        }
        const evidence = launcher.evidence(
            proposal: state.proposal,
            revision: state.revision,
        ) else |cause| {
            return err(UpdateProblem.launcher(cause))
        }
        const action = state.next(expected: state.proposal, evidence: evidence, rollback: rollback)
        return ok(UpdateView { state: state, rollback: rollback, action: action })
    }

    /// 只读刷新。回退预览不会停止服务。
    /// operation: 启动器登记的操作名
    /// rollback: 是否查看撤销计划
    tool preview(operation: String, rollback: Bool) -> Result[UpdateView, UpdateProblem] {
        return observe(operation: operation, rollback: rollback)
    }

    /// 按上次展示的完整状态至多推进一步。结果不明时重新查看。
    /// shown: 可信桌面刚展示的计划
    tool proceed(shown: UpdateView) -> Result[slots.State, UpdateProblem] uses fire {
        const state = shown.state
        const current = observe(operation: state.proposal.operation, rollback: shown.rollback)?
        if current != shown {
            return err(UpdateProblem.refresh)
        }
        const action = current.action
        if action == slots.Next.inspect {
            return err(UpdateProblem.inspect)
        }
        if action == slots.Next.prompt or action == slots.Next.probe or action == slots.Next.finished {
            return ok(state)
        }
        const result = fire launcher.advance(
            proposal: state.proposal,
            revision: state.revision,
            action: action,
        )
            compensate none
        const updated = result else |cause| {
            return err(UpdateProblem.launcher(cause))
        }
        if not state.accepts(action: action, updated: updated) {
            return err(UpdateProblem.inspect)
        }
        return ok(updated)
    }
}
