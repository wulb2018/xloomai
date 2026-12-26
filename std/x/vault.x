use std.system

/// 操作系统的主体标识。平台编码由提供方解释。
pub record Principal {
    authority: String
    subject: Bytes
    groups: List[Bytes]
}

/// 此值只用于比对，不授予访问权。目标为宿主批准的精确服务标识。
pub record Binding {
    subject: Bytes
    authority: String
    instance: Bytes
    caller: Bytes
    target: String
    purpose: String
    grant: I64
}

/// 不含秘密的配置引用，不能当作原始凭据发送。
pub record Reference {
    slot: String
    generation: I64
    binding: Binding
    backend: Backend
}

/// 不自动回退到其他存储。
pub choice Backend {
    platform
    external
    memory
    restricted_file
}

/// 仅包含公开证书信息，不提供私钥材料。
pub record Certificate {
    store: String
    identifier: Bytes
    subject: String
    issuer: String
    valid_from: I64
    valid_until: I64
}

/// 权限和可用性失败与平台错误区分。
pub choice Failure {
    denied
    locked
    unavailable
    no_session
    changed
    missing
    invalid
    uncertain
    host(cause: system.SystemErr)
}

/// 旧配置或已有代的变更。来源和目标都是宿主配置键。
pub record Change {
    operation: String
    prior: Reference
    destination: Backend
    kind: ChangeKind
}

/// 同库更新时使用 rotate。迁移只改变存储位置。
pub choice ChangeKind {
    transfer
    rotate
}

/// 日志由提供方持久化，调用方不能自行推进阶段。
pub choice Stage {
    original
    copied
    verified
    switched
    restored
    uncertain
}

/// 受控操作快照，版本用于拒绝并发更新。
pub record Journal {
    change: Change
    revision: I64
    stage: Stage
    candidate: Option[Reference]
    current: Reference
}

/// 下一次原子操作。核实状态前不得写入。
pub choice Action {
    stage
    verify
    switch_to_new
    restore
    discard
    done
    inspect
}

/// 访问前核对引用的一致性，仍须由宿主独立鉴权。
pub fn (r: Reference) matches(binding: Binding) -> Bool {
    if r.generation <= 0 or r.slot.trim().is_empty() or r.binding != binding {
        return false
    }
    if binding.subject.len() == 0 or binding.authority.trim().is_empty() or binding.grant <= 0 {
        return false
    }
    return binding.instance.len() > 0 and binding.caller.len() > 0 and not binding.target.trim().is_empty() and not binding.purpose.trim().is_empty()
}

fn (r: Reference) successor(old: Reference, backend: Backend) -> Bool {
    return r.matches(
        old.binding,
    ) and r.slot == old.slot and r.generation > old.generation and r.backend == backend
}

/// 每次先读取最新日志，校验意图、授权上下文和代际再决定一步。
pub fn (j: Journal) plan(change: Change, live: Binding, rollback: Bool) -> Action {
    const old = change.prior
    if j.change != change or j.revision <= 0 or change.operation.trim().is_empty() or not old.matches(
        live,
    ) {
        return Action.inspect
    }
    if (change.kind == ChangeKind.rotate) != (change.destination == old.backend) {
        return Action.inspect
    }
    if j.stage == Stage.original {
        if j.current != old or j.candidate.is_some() {
            return Action.inspect
        }
        if rollback {
            return Action.done
        }
        return Action.stage
    }
    if j.stage == Stage.restored {
        if rollback and j.candidate.is_none() and (
            j.current == old
            or j.current.successor(old: old, backend: old.backend)
        ) {
            return Action.done
        }
        return Action.inspect
    }
    const candidate = j.candidate else {
        return Action.inspect
    }
    if not candidate.successor(old: old, backend: change.destination) {
        return Action.inspect
    }
    if j.stage == Stage.switched {
        if j.current != candidate {
            return Action.inspect
        }
        if rollback {
            return Action.restore
        }
        return Action.done
    }
    if j.current != old {
        return Action.inspect
    }
    if j.stage == Stage.copied or j.stage == Stage.verified {
        if rollback {
            return Action.discard
        }
        if j.stage == Stage.copied {
            return Action.verify
        }
        return Action.switch_to_new
    }
    return Action.inspect
}

/// 身份、公开证书和系统随机源均须分别授权。
pub interface Identity @1 {
    fn principal() -> Result[Principal, Failure]
    fn roots(store: String) -> Result[List[Certificate], Failure]
    fn entropy(length: I64) -> Result[Bytes, Failure]
}

/// 只允许在同一提供方内操作，离开作用域关闭借用。
pub distinct AccessId = I64

/// 不导出实际值。上下文和主体验证由提供方完成。
pub interface Credentials @1 resource {
    fn open(reference: Reference) -> Result[AccessId, Failure]
    fn check(id: AccessId, binding: Binding) -> Result[Bool, Failure]
    fn close(id: AccessId)
}

/// 变更通过独立授权的管理端，禁止普通使用方隐式升级。
pub interface Administration @1 {
    fn inspect(change: Change) -> Result[Journal, Failure]
    fn advance(change: Change, revision: I64, action: Action) -> Result[Journal, Failure] uses fire
}
