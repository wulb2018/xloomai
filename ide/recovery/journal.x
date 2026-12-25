/// 离线提供方的持久阶段。每次 step 只跨越一个边界。
pub choice Phase {
    empty
    intent
    content
    dispatched
    committed
    sent
    acknowledged
}

/// 模拟一个不可重复的外界操作，独立于主控保存的阶段。
pub record FakeProvider {
    operation: String
    payload: String
    receipt: Option[String]
    writes: I64
    received: Bool
}

/// 每次仅追踪一个操作，操作号由调用方确定。
pub record Journal {
    operation: String
    payload: String
    phase: Phase
    result: Option[String]
}

/// 主控需要执行的下一步。
pub choice Step {
    persist
    consult
    confirm
    finished
}

/// 用同一操作号和内容校验恢复现场。查询不到外部结果不代表操作没发生。
pub fn (var j: Journal) step(provider: FakeProvider) -> Step {
    if j.operation.trim().is_empty() or j.operation != provider.operation or j.payload != provider.payload {
        return Step.confirm
    }
    if j.phase == Phase.empty or j.phase == Phase.intent or j.phase == Phase.content {
        if provider.writes != 0 or provider.receipt.is_some() or provider.received or j.result.is_some() {
            return Step.confirm
        }
        if j.phase == Phase.empty {
            set j.phase = Phase.intent
        } else if j.phase == Phase.intent {
            set j.phase = Phase.content
        } else {
            set j.phase = Phase.dispatched
        }
        return Step.persist
    }
    if provider.writes != 1 or provider.receipt.is_none() {
        return Step.confirm
    }
    if j.phase == Phase.dispatched {
        if j.result.is_some() or provider.received {
            return Step.confirm
        }
        set j.result = provider.receipt
        set j.phase = Phase.committed
        return Step.persist
    }
    if j.result != provider.receipt {
        return Step.confirm
    }
    if j.phase == Phase.committed {
        if not provider.received {
            return Step.consult
        }
        set j.phase = Phase.sent
        return Step.persist
    }
    if not provider.received {
        return Step.confirm
    }
    if j.phase == Phase.sent {
        set j.phase = Phase.acknowledged
        return Step.persist
    }
    return Step.finished
}

/// 仅在首次持久记录 dispatched 的同一次执行中调用。掉电后不可补发。
pub fn (var p: FakeProvider) perform(j: Journal, result: String) -> Bool {
    if j.phase != Phase.dispatched or j.result.is_some() or j.operation.trim().is_empty() {
        return false
    }
    if j.operation != p.operation or j.payload != p.payload or p.writes != 0 or p.receipt.is_some() or p.received {
        return false
    }
    set p.receipt = some(result)
    set p.writes = 1
    return true
}

/// 模拟智能体端按操作号持久去重，首次接收才返回 true。
pub fn (var p: FakeProvider) deliver(j: Journal) -> Bool {
    if p.received or j.phase != Phase.committed or p.writes != 1 or p.receipt.is_none() {
        return false
    }
    if j.operation.trim().is_empty() or j.operation != p.operation or j.payload != p.payload or j.result != p.receipt {
        return false
    }
    set p.received = true
    return true
}
