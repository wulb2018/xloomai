use std.json
use std.text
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

/// 授权页与本次请求的撤销指示。提供方收回且本地保存完成后才显示成功。
pub record HistoryStep {
    page: ApprovalPage
    withdraw: Bool
    provider_serial: Option[I64]
    note: String
}

/// 绑定原始决定的候选。value 是目录根或本地工具的声明摘要。
pub record ApprovalCandidate {
    index: I64
    value: String
    approval: Approval
}

// 每个操作只走一条路径。只有面板核实后的确认才会改变长期决定。
choice DirectStep {
    reuse(serial: I64)
    inspect_tree
    display(page: Presentation)
    temporary(page: Presentation)
    register(page: Presentation)
}

record WriteReceipt {
    confirmed: Bool
    detail: String
}

record ProviderAccess {
    create: Bool
    total: I64
}

/// 每个实例只绑定一个可信提供方和主体。只能由私有宿主调用，无资源放行能力。
strand Permissions @1 {
    keep approvals: List[Approval] = []
    keep withdrawals: List[Withdrawal] = []
    keep watermark: I64 = 0
    keep last_ticket: I64 = 0
    var pending_offer: Option[Presentation] = none

    /// 仅在首次提出申请、两边都没有记录时允许独占创建。其余情况只恢复已有账本。
    /// purpose: 首次提出 propose、继续核对 confirm、撤销 withdraw
    /// exists: 可信宿主观察到同一分类的提供方文件。实际打开仍要由提供方核实。
    tool provider_access(
        principal: String,
        provider: String,
        purpose: String,
        exists: Bool,
    ) -> Result[ProviderAccess, String] {
        hold {
            if principal.trim().is_empty() or provider.trim().is_empty() or not [
                "propose",
                "confirm",
                "withdraw",
            ].contains(purpose) {
                return err("授权提供方或操作无效。")
            }
            const total = approvals.len()
            if total > 128 or (purpose == "withdraw" and total == 0) {
                return err("授权历史不完整，请核对记录。")
            }
            for previous in approvals {
                const scope = previous.binding.scope
                if scope.principal != principal or scope.provider != provider {
                    return err("授权历史与提供方不一致，请核对记录。")
                }
            }
            if not exists and (purpose != "propose" or total != 0 or not withdrawals.is_empty()) {
                return err("原授权账本缺失，请核对记录。")
            }
            return ok(ProviderAccess { create: not exists, total: total })
        }
    }

    /// 仅在用户专门确认常驻后，由持有全局任务锁的宿主调用。不查询或保存长期授权。
    /// held: 正在占用任务锁的目录数
    /// unknown: 无法确认任务锁状态的目录数
    /// pending: 锁空闲、尚未建日志且没有失败记录的目录数
    tool resident_admission(
        task: String,
        command: String,
        system_root: String,
        held: I64,
        unknown: I64,
        pending: I64,
    ) -> Result[ResidentHandoff, String] {
        var slots = 10
        for count in [held, unknown, pending] {
            if count < 0 {
                return err("无法核对常驻任务数。")
            }
            if count >= slots {
                return err("已有十项常驻任务，请先检查状态。")
            }
            set slots = slots - count
        }
        const order = desktop_order(task: task, command: command, system_root: system_root)?
        return ok(ResidentHandoff {
            fingerprint: order.fingerprint,
            message: "已交给独立监督者 \{task}。输入 /常驻任务 查看状态，关闭窗口不会停止它。",
        })
    }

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

    /// 使用可信宿主提供的对象和模型信息生成用途和提示。不能据此打开资源。
    tool scope_for(
        provider: String,
        app: String,
        address: String,
        model: String,
        path: String,
        program: String,
        server: String,
        method: String,
    ) -> Result[PermissionScope, String] {
        return describe_scope(
            provider: provider,
            app: app,
            address: address,
            model: model,
            path: path,
            program: program,
            server: server,
            method: method,
        )
    }

    /// 桌面长效申请共用的确认流程。仅这次不登记，不占用展示编号。
    tool authorize(
        offer: Offer,
        expected: Option[Presentation],
        once: Bool,
    ) -> Result[Presentation, String] {
        set pending_offer = none
        const next = preview(offer)?
        if offer.evidence.serial != approvals.len() + 1 or offer.expires > watermark + 604800000 {
            return err("stale")
        }
        const seen = expected else {
            if once {
                return err("review")
            }
            return ok(next)
        }
        if seen != next {
            return err("stale")
        }
        if once {
            const name = offer.evidence.binding.scope.provider
            if name != "local-write-file-v1" and name != "local-create-file-v1" {
                return err("review")
            }
            return ok(next)
        }
        const checked = present(offer)?
        const serial = decide(expected: seen, remember: true)?
        if checked != seen or serial != offer.evidence.serial {
            return err("stale")
        }
        return ok(checked)
    }

    /// 本机单对象操作的审批路径。先核对同一对象，再检查目录候选。
    /// stage: 来自主控和受信窗口共同核实的 initial、directory、single 或 exact
    /// tree: 本次还需核对父目录。没有可用目录后只能退回同一个单对象申请
    /// prior: 提供方按最后一个相同绑定重新核实的凭证
    /// expected: 宿主原先保留的整页，不能根据页面输入构造
    tool direct_step(
        offer: Offer,
        prior: Option[Evidence],
        expected: Option[Presentation],
        stage: String,
        tree: Bool,
    ) -> Result[DirectStep, String] {
        hold {
            const evidence = offer.evidence
            if not evidence.verified or evidence.sensitive or evidence.delegated or evidence.preview {
                return err("review")
            }
            const scope = evidence.binding.scope
            const write = ["local-write-file-v1", "local-create-file-v1"].contains(scope.provider)
            const file = write or scope.provider == "local-read-file-v1"
            const initial = stage == "initial"
            if not file and not [
                "local-directory-v1",
                "local-program-v1",
                "local-command-v1",
            ].contains(scope.provider) {
                return err("provider")
            }
            if offer.evidence.serial != approvals.len() + 1 or initial != expected.is_none() {
                return err("stale")
            }
            if tree and (not file or (not initial and stage != "directory")) {
                return err("review")
            }
            if not initial and stage != "exact" and not (
                stage == "directory"
                and tree
            ) and not (stage == "single" and write) {
                return err("review")
            }
            match prior {
                none => {}
                some(proof) => {
                    if proof.binding != evidence.binding or latest(
                        proof.binding,
                    ) != some(proof.serial) {
                        return err("stale")
                    }
                    if may_request(proof) {
                        if not initial {
                            return err("stale")
                        }
                        return ok(DirectStep.reuse(proof.serial))
                    }
                }
            }
            if tree {
                if not initial {
                    const shown = authorize(offer: offer, expected: none, once: false)?
                    if expected != some(shown) {
                        return err("stale")
                    }
                }
                return ok(DirectStep.inspect_tree)
            }
            const page = authorize(offer: offer, expected: expected, once: stage == "single")?
            if initial {
                return ok(DirectStep.display(page))
            }
            if stage == "single" {
                return ok(DirectStep.temporary(page))
            }
            return ok(DirectStep.register(page))
        }
    }

    /// 文件和目录写入共用的本机回执。只有 confirmed 可送往主控，detail 留在可信窗口。
    /// provider: 实际执行写入的提供方；一次性审批只适用于单文件
    /// verified: 提供方已核实操作对象。独占新建用执行前的空位凭证
    /// recorded: 长期决定已登记使用并成功保存。仅这次不能登记
    /// backup: 实际生成的备份位置。覆盖必须有备份，新建不应有备份
    /// fault: 提供方返回的本机错误。写入可能已经发生
    tool write_receipt(
        kind: String,
        provider: String,
        once: Bool,
        verified: Bool,
        recorded: Bool,
        backup: Option[String],
        fault: Option[String],
    ) -> WriteReceipt {
        const create = kind == "create"
        const tree = provider == "local-tree-write-v1"
        const direct = (create and provider == "local-create-file-v1") or (
            kind == "write"
            and provider == "local-write-file-v1"
        )
        const scope_ok = direct or (tree and not once and (create or kind == "write"))
        const location = backup.unwrap_or("")
        const valid_backup = (create and backup.is_none()) or (
            not create
            and not location.trim().is_empty()
        )
        const confirmed = scope_ok and verified and recorded != once and valid_backup and fault.is_none()
        if confirmed and create {
            return WriteReceipt { confirmed: true, detail: "新建完成" }
        }
        var detail = ""
        if not confirmed {
            const error = fault.unwrap_or("")
            set detail = "写入未确认，请核对文件和 X-Recovery，不要自动重试。\{error}"
        }
        if not location.trim().is_empty() {
            set detail = "\{detail}原件备份在 \{location}"
        }
        return WriteReceipt { confirmed: confirmed, detail: detail }
    }

    /// 从最近一项向前选出需提供方重新验证的目录或工具。历史文字只能用于定位候选。
    tool prior_candidate(
        app: String,
        publisher: String,
        prefix: String,
        path: String,
        before: I64,
    ) -> Option[ApprovalCandidate] {
        if before < 0 or before > approvals.len() or prefix.is_empty() {
            return none
        }
        var index = before
        while index > 0 {
            set index = index - 1
            const a = approvals[index]
            const b = a.binding
            if b.scope.app != app or b.scope.publisher != publisher or not b.purpose.starts_with(
                prefix,
            ) {
                continue
            }
            const value = text.slice(
                s: b.purpose,
                start: prefix.chars().len(),
                end: b.purpose.chars().len(),
            )
            if path.is_empty() {
                if b.scope.provider != "connector-tool-v1" {
                    continue
                }
            } else if (
                b.scope.provider != "local-tree-read-v1"
                and b.scope.provider != "local-tree-write-v1"
            ) or value.is_empty() or not path.starts_with("\{value}/") {
                continue
            }
            return some(ApprovalCandidate { index: index, value: value, approval: a })
        }
        return none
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

    /// 可信宿主提供当前账本的身份与原页面。只在完整记录仍匹配时提出撤销。
    tool navigate(
        action: String,
        index: I64,
        seen: Option[History],
        provider: String,
        principal: String,
    ) -> Result[HistoryStep, String] {
        var target = index
        var revoking = false
        if action == "open" {
            set target = -1
        } else {
            if index < 0 or index >= approvals.len() or seen.is_none() or history(index) != seen {
                return err("stale")
            }
            if action == "older" and index > 0 {
                set target = index - 1
            } else if action == "newer" {
                set target = index + 1
            } else if action == "withdraw" {
                set revoking = true
            } else {
                return err("range")
            }
        }
        const page = browse(target)?
        var result = HistoryStep { page: page, withdraw: false, provider_serial: none, note: "" }
        const item = page.record_seen else {
            return ok(result)
        }
        const a = item.approval
        const scope = a.binding.scope
        const both = scope.principal == principal and scope.provider == provider
        if revoking {
            if item.withdrawal.is_some() or (not both and provider != "local-directory-v1") {
                return err("stale")
            }
            set result.withdraw = true
            if both {
                set result.provider_serial = some(a.serial)
            }
        }
        if revoking or item.withdrawal.is_some() {
            if both {
                set result.note = "本机授权已撤销，下次将重新询问。"
            } else {
                set result.note = "已在本地撤销。请另行核对提供方和已打开的资源。"
            }
        } else if latest(a.binding) != some(a.serial) {
            set result.note = "同一范围已有更新的决定，旧记录不能继续使用。"
        }
        return ok(result)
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
        // 同一绑定的新决定会取代旧决定。新决定撤销或过期也不能回退。
        if latest(proof.binding) != some(proof.serial) {
            return false
        }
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
