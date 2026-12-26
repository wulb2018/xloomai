use std.fs
use std.json
use std.text
use std.vault

/// 由可信宿主从批准的厂商策略和授权上下文生成，绝不从工具参数导入。
pub record ServiceGrant {
    version: I64
    route: Route
    reference: vault.Reference
}

/// 不在错误中包含凭据、主体、配置内容或服务地址。
pub choice AccessProblem {
    unreadable
    invalid
    changed
    credential(cause: vault.Failure)
}

/// 每个实例固定一个聊天或转写授权。无原始密钥、写入或发送权限。
strand Access @1 {
    need home: fs.Folder@1
    need approval: fs.Folder@1
    need credentials: vault.Credentials@1
    keep pinned: Option[ServiceGrant] = none

    fn permission() -> Result[ServiceGrant, AccessProblem] {
        if approval.can_write() {
            return err(AccessProblem.invalid)
        }
        const raw = approval.read(path: "service.json", start: 0, len: 65537) else {
            return err(AccessProblem.unreadable)
        }
        if raw.len() > 65536 {
            return err(AccessProblem.invalid)
        }
        const content = text.decode(raw) else {
            return err(AccessProblem.invalid)
        }
        const grant = json.decode_strict[ServiceGrant](content) else {
            return err(AccessProblem.invalid)
        }
        const key = grant.reference
        const provider = grant.route.chosen.provider
        if grant.version != 1 or provider != key.slot or not key.matches(
            key.binding,
        ) or provider == "ollama" {
            return err(AccessProblem.invalid)
        }
        var purpose = "chat"
        if grant.route.voice {
            set purpose = "voice"
        }
        if key.binding.purpose != purpose {
            return err(AccessProblem.invalid)
        }
        match grant.route.custom {
            some(vendor) => {
                if not vendor.keyed or vendor.id != provider or not vendor.url.starts_with(
                    "https://",
                ) {
                    return err(AccessProblem.invalid)
                }
            }
            none => {
                if provider.starts_with("custom-") {
                    return err(AccessProblem.invalid)
                }
            }
        }
        return ok(grant)
    }

    fn settings() -> Result[Bytes, AccessProblem] {
        if home.can_write() {
            return err(AccessProblem.invalid)
        }
        const raw = home.read(path: "settings.json", start: 0, len: 1048577) else {
            return err(AccessProblem.unreadable)
        }
        if raw.len() > 1048576 {
            return err(AccessProblem.invalid)
        }
        return ok(raw)
    }

    /// 仅检查当前配置对应的凭据能否借用。实际发送仍由宿主独立核验。
    tool available(voice: Bool) -> Result[Bool, AccessProblem] {
        hold {
            const grant = permission()?
            if grant.route.voice != voice or (pinned.is_some() and pinned != some(grant)) {
                return err(AccessProblem.changed)
            }
            const raw = settings()?
            const config = decode(raw) else {
                return err(AccessProblem.invalid)
            }
            if config.route_for(voice) != some(grant.route) {
                return err(AccessProblem.changed)
            }
            const checked = check(grant.reference) else |why| {
                return err(AccessProblem.credential(why))
            }
            if settings()? != raw or permission()? != grant {
                return err(AccessProblem.changed)
            }
            if checked and pinned.is_none() {
                set pinned = copy(some(grant))
            }
            return ok(checked)
        }
    }

    fn check(key: vault.Reference) -> Result[Bool, vault.Failure] {
        resource id = credentials.open(key)?
        const answer = credentials.check(id: id, binding: key.binding)
        credentials.close(id)
        return answer
    }
}
