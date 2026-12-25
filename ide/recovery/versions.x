// 工作版本只保存清单身份和状态引用，不包含应用数据。
/// 已封存的候选清单。manifest 指向包含来源、构建物、依赖与所需许可的不可变记录。
pub record Release {
    app: String
    publisher: String
    manifest: String
    permissions: String
    format: String
}

/// 正在使用和最近一次健康启动的版本。
pub record Versions {
    current: Release
    previous: Option[Release]
    generation: I64
}

/// 对指定候选的一次独立启动验证。
pub record Trial {
    candidate: Release
    base: I64
    built: Bool
    healthy: Bool
    approved: Bool
    compatible: Bool
    backup_confirmed: Bool
}

/// 本次切换的决定。需要备份恢复时不直接更换当前记录。
pub choice Switch {
    stale
    invalid
    review
    failed
    restore_separately
    switched
}

/// 在副本上验证并准备下一代，外层提交成功后才发布这个副本。
pub fn (var v: Versions) promote(check: Trial, rollback: Bool) -> Switch {
    const next = check.candidate
    if v.generation < 1 or v.generation != check.base or v.generation == 9223372036854775807 {
        return Switch.stale
    }
    if next.app.is_empty() or next.app != v.current.app or next.manifest.is_empty() or next.publisher.is_empty() {
        return Switch.invalid
    }
    if next.manifest == v.current.manifest or next.format.is_empty() or next.permissions.is_empty() {
        return Switch.invalid
    }
    if rollback and v.previous != some(next) {
        return Switch.invalid
    }
    if not check.approved {
        return Switch.review
    }
    if not check.built or not check.healthy {
        return Switch.failed
    }
    if not check.compatible {
        if check.backup_confirmed {
            return Switch.restore_separately
        }
        return Switch.review
    }
    set v.previous = some(v.current)
    set v.current = next
    set v.generation = v.generation + 1
    return Switch.switched
}

/// 权限的完整显示范围。object_key 由可信提供方重新解析，不能以显示路径替代。
pub record Scope {
    app: String
    publisher: String
    principal: String
    provider: String
    operation: String
    object_key: String
    limits: String
}

/// 上次用户决定的索引，不包含令牌。
pub record Consent {
    scope: Scope
    serial: I64
    issued: I64
    expires: I64
    revoked: Bool
}

/// 重新发起请求时的证据。敏感操作、转授和草稿始终重新确认。
pub record Request {
    scope: Scope
    serial: I64
    now: I64
    verified: Bool
    sensitive: Bool
    delegated: Bool
    preview: Bool
}

/// true 只允许请求提供方重新打开资源，不能代替提供方的检查。
pub fn (saved: Consent) may_reopen(request: Request) -> Bool {
    if saved.revoked or request.preview or request.sensitive or request.delegated or not request.verified {
        return false
    }
    if saved.serial <= 0 or request.serial != saved.serial or saved.scope != request.scope {
        return false
    }
    if saved.issued < 0 or request.now < saved.issued or request.now >= saved.expires {
        return false
    }
    const s = saved.scope
    for part in [s.app, s.publisher, s.principal, s.provider, s.operation, s.object_key, s.limits] {
        if part.trim().is_empty() {
            return false
        }
    }
    return true
}

/// 吊销已有记录，重复调用不产生新授权。
pub fn (var saved: Consent) revoke() {
    set saved.revoked = true
}
