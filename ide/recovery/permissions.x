use std.json
use std.time

/// 宿主核实的审批范围。没有可信发布者时，scope.publisher 绑定本次内容身份。
pub record Binding {
    scope: Scope
    capability: String
    purpose: String
    directory_key: Option[String]
    policy_version: I64
    generation: I64
}

/// 仅由可信宿主传入，serial 由提供方单调分配。不可转发模型构造的证据。
pub record Evidence {
    binding: Binding
    serial: I64
    verified: Bool
    sensitive: Bool
    delegated: Bool
    preview: Bool
}

/// 已向用户完整展示的申请。期限是绝对 Unix 毫秒。
pub record Offer {
    evidence: Evidence
    expires: I64
}

/// 每次展示有独立编号，重开同一申请也不能接受上一页的迟到确认。
pub record Presentation {
    ticket: I64
    offer: Offer
}

/// 历史决定与最近一次实际使用。撤销另记，不删除原始决定。
pub record Approval {
    binding: Binding
    serial: I64
    issued: I64
    expires: I64
    last_used: Option[I64]
}

/// 对同一提供方编号只写一次。
pub record Withdrawal {
    serial: I64
    at: I64
}

/// 用户可查的原始范围及本地撤销状态。未撤销不等于提供方授权有效。
pub record History {
    approval: Approval
    withdrawal: Option[Withdrawal]
}

fn (item: Approval) matches(proof: Evidence, now: I64) -> Bool {
    if item.binding != proof.binding or now < item.last_used.unwrap_or(item.issued) {
        return false
    }
    const saved = Consent {
        scope: item.binding.scope,
        serial: item.serial,
        issued: item.issued,
        expires: item.expires,
        revoked: false,
    }
    return saved.may_reopen(Request {
        scope: proof.binding.scope,
        serial: proof.serial,
        now: now,
        verified: proof.verified,
        sensitive: proof.sensitive,
        delegated: proof.delegated,
        preview: proof.preview,
    })
}

/// 本地历史页。状态不代表真实资源仍可用。编号用字符串，避免浏览器丢失精度。
pub record ApprovalPage {
    index: I64
    total: I64
    state: String
    serial_text: String
    generation_text: String
    policy_text: String
    record_seen: Option[History]
}

/// 每个实例只绑定一个可信提供方和主体。只能由私有宿主调用，无资源放行能力。
strand Permissions @1 {
    keep approvals: List[Approval] = []
    keep withdrawals: List[Withdrawal] = []
    keep watermark: I64 = 0
    keep last_ticket: I64 = 0
    var pending_offer: Option[Presentation] = none

    fn timestamp() -> I64 {
        const now = time.unix_ms(time.now())
        if now < watermark {
            return -1
        }
        set watermark = now
        return now
    }

    /// 桌面记忆申请的截止时间。在展示前确定，重新核对与批准沿用原值。
    tool offer_expiry() -> Option[I64] {
        const now = timestamp()
        if now < 0 {
            return none
        }
        return some(now + (7 * 24 * 60 * 60 * 1000))
    }

    fn candidate(offer: Offer, now: I64) -> Result[Approval, String] {
        const proof = offer.evidence
        const binding = proof.binding
        if approvals.len() >= 128 or json.encode(offer).bytes().len() > 8192 {
            return err("limit")
        }
        if binding.generation <= 0 or binding.policy_version <= 0 or binding.capability.trim().is_empty() or binding.purpose.trim().is_empty() {
            return err("invalid")
        }
        if binding.directory_key.unwrap_or("-").trim().is_empty() {
            return err("invalid")
        }
        for prior in approvals {
            if prior.serial >= proof.serial or prior.binding.scope.principal != binding.scope.principal or prior.binding.scope.provider != binding.scope.provider {
                return err("stale")
            }
        }
        const item = Approval {
            binding: binding,
            serial: proof.serial,
            issued: now,
            expires: offer.expires,
            last_used: none,
        }
        if not item.matches(proof: proof, now: now) {
            return err("review")
        }
        return ok(item)
    }

    fn lookup(serial: I64) -> Option[History] {
        for approval in approvals {
            if approval.serial == serial {
                for event in withdrawals {
                    if event.serial == serial {
                        return some(History { approval: approval, withdrawal: some(event) })
                    }
                }
                return some(History { approval: approval, withdrawal: none })
            }
        }
        return none
    }

    /// 预览下一次审批，不占用提供方锁。不能直接用于 decide。
    tool preview(offer: Offer) -> Result[Presentation, String] {
        candidate(offer: offer, now: timestamp())?
        if last_ticket == 9223372036854775807 {
            return err("limit")
        }
        return ok(Presentation { ticket: last_ticket + 1, offer: offer })
    }

    /// 重新核对完整申请后产生一次可消费的确认。
    tool present(offer: Offer) -> Result[Presentation, String] {
        set pending_offer = none
        const page = preview(offer)?
        set last_ticket = last_ticket + 1
        set pending_offer = copy(some(page))
        return ok(page)
    }

    /// 仅在用户明确同意长期保存后提交。拒绝或不匹配也消耗本次申请。
    /// expected: 重新核实的完整申请
    /// remember: 用户是否明确要求记住
    tool decide(expected: Presentation, remember: Bool) -> Result[I64, String] {
        const shown = pending_offer
        set pending_offer = none
        if not remember or shown != some(expected) {
            return err("review")
        }
        const item = candidate(offer: expected.offer, now: timestamp())?
        approvals.push(copy(item))
        return ok(item.serial)
    }

    /// 按登记次序分页，每次返回一项。索引从零开始。
    /// index: 历史记录索引
    tool history(index: I64) -> Option[History] {
        if index < 0 or index >= approvals.len() {
            return none
        }
        return lookup(approvals[index].serial)
    }

    /// 首次传 -1 表示最新一条。空记录不产生授权。
    /// index: 从零开始的原始登记顺序
    tool browse(index: I64) -> Result[ApprovalPage, String] {
        const total = approvals.len()
        if index < -1 or index >= total {
            return err("range")
        }
        var position = index
        if position == -1 {
            set position = total - 1
        }
        if total == 0 {
            return ok(ApprovalPage {
                index: -1,
                total: 0,
                state: "empty",
                serial_text: "",
                generation_text: "",
                policy_text: "",
                record_seen: none,
            })
        }
        const item = lookup(approvals[position].serial) else {
            return err("missing")
        }
        const grant = item.approval
        const now = time.unix_ms(time.now())
        var status = "recorded"
        if item.withdrawal.is_some() {
            set status = "withdrawn"
        } else if now < watermark or now < grant.issued {
            set status = "clock"
        } else if now >= grant.expires {
            set status = "expired"
        }
        return ok(ApprovalPage {
            index: position,
            total: total,
            state: status,
            serial_text: "\{grant.serial}",
            generation_text: "\{grant.binding.generation}",
            policy_text: "\{grant.binding.policy_version}",
            record_seen: some(item),
        })
    }

    /// 本地撤销前复核用户看到的完整记录，包含最后使用和撤销状态。
    /// expected: 由可信窗口宿主保留，禁止从网页重新构造
    tool withdraw_visible(expected: History) -> Bool {
        if lookup(expected.approval.serial) != some(expected) {
            return false
        }
        return revoke_local(expected.approval.serial)
    }

    fn eligible(proof: Evidence, now: I64) -> Bool {
        const item = lookup(proof.serial) else {
            return false
        }
        return not item.withdrawal.is_some() and item.approval.matches(proof: proof, now: now)
    }

    /// 查找最后一次完全相同的授权，不允许回退到曾经的旧决定。
    tool latest(binding: Binding) -> Option[I64] {
        var found: Option[I64] = none
        for item in approvals {
            if item.binding == binding {
                set found = some(item.serial)
            }
        }
        return found
    }

    /// 仅判断是否可向提供方提出重新打开请求，不签发资源，不更新最后使用时间。
    /// proof: 此刻重新核验的目标与提供方撤销代
    tool may_request(proof: Evidence) -> Bool {
        return eligible(proof: proof, now: timestamp())
    }

    /// 提供方确认本次使用成功后才登记。
    /// proof: 已成功使用的对象及授权代
    tool used(proof: Evidence) -> Bool {
        const now = timestamp()
        if not eligible(proof: proof, now: now) {
            return false
        }
        for i in 0..approvals.len() {
            if approvals[i].serial == proof.serial {
                set approvals[i].last_used = some(now)
                return true
            }
        }
        return false
    }

    /// 本地撤销始终优先。时钟倒退也可撤销，采用最近一次观测的时间下界。
    /// serial: 原批准编号
    tool withdraw(serial: I64) -> Bool {
        return revoke_local(serial)
    }

    fn revoke_local(serial: I64) -> Bool {
        set pending_offer = none
        const item = lookup(serial) else {
            return false
        }
        if not item.withdrawal.is_some() {
            timestamp()
            withdrawals.push(Withdrawal { serial: serial, at: watermark })
        }
        return true
    }
}
