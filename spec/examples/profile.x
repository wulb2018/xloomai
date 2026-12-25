use std.vault

/// 每次只推进一个可核对的步骤，不读取任何秘密值。
strand Profile @1 {
    need admin: vault.Administration@1
    need credentials: vault.Credentials@1

    /// 检查当前配置是否仍可用。
    /// reference: 来自宿主配置的非秘密引用
    /// live: 期望的调用上下文
    tool available(reference: vault.Reference, live: vault.Binding) -> Result[Bool, vault.Failure] {
        if not reference.matches(live) {
            return ok(false)
        }
        resource access = credentials.open(reference)?
        const allowed = credentials.check(id: access, binding: live)
        credentials.close(access)
        return allowed
    }

    /// 在继续和撤销前都先查权威记录。只有宿主可签发授权上下文。
    /// change: 稳定的意图
    /// live: 期望的调用上下文
    /// rollback: 撤销当前变更
    tool step(
        change: vault.Change,
        live: vault.Binding,
        rollback: Bool,
    ) -> Result[vault.Action, vault.Failure] uses fire {
        const before = admin.inspect(change)?
        const action = before.plan(change: change, live: live, rollback: rollback)
        if action == vault.Action.done or action == vault.Action.inspect {
            return ok(action)
        }
        const updated = fire admin.advance(
            change: change,
            revision: before.revision,
            action: action,
        )?
            compensate none
        if updated.revision <= before.revision {
            return err(vault.Failure.uncertain)
        }
        return ok(updated.plan(change: change, live: live, rollback: rollback))
    }
}
