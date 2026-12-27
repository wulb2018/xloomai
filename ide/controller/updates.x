use std.encode
use std.hash
use std.json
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

/// 本机独立登记的版本、签名包摘要、数据格式和权限说明。
pub record Edition {
    version: String
    archive: String
    schema: String
    permissions: List[String]
}

/// 由稳定启动器从信任目录、已验签的包及当前安装取得。
pub record InstallReview {
    action: String
    installation: String
    product: String
    publisher: String
    operation: String
    revision: I64
    previous: Option[Edition]
    candidate: Edition
    proposal: String
}

/// 确认只针对本次展示。配置仅跟踪安装身份，不保存用户数据。
pub record Consent {
    ticket: String
    config: String
}

/// 只记录已由启动器核验过的步骤。未确认的切换不算成功。
pub record Journey {
    state: slots.State
    actions: List[slots.Next]
    next: slots.Next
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
        const result = fire advance(shown)
            compensate none
        return result
    }

    fn advance(shown: UpdateView) -> Result[slots.State, UpdateProblem] uses fire {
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

    fn check_pair(previous: Edition, candidate: Edition) -> Result[Unit, String] {
        if previous.version == candidate.version or previous.archive == candidate.archive or previous.schema != candidate.schema or candidate.schema.trim().is_empty() {
            return err("目标重复或应用数据格式不兼容，保留当前版本。")
        }
        return ok(())
    }

    /// 在登记提案前拒绝不兼容的数据格式。
    /// previous: 当前版本
    /// candidate: 已核验的目标版本
    tool compatible(previous: Edition, candidate: Edition) -> Result[Unit, String] {
        return check_pair(previous: previous, candidate: candidate)
    }

    /// 核对安装、版本兼容性和完整操作身份。确认凭据由可信调用方另行比对。
    /// review: 独立目录中的版本、权限及操作事实
    tool consent(review: InstallReview) -> Result[Consent, String] {
        const new = review.candidate
        if review.installation.trim().is_empty() or new.version.is_empty() or new.schema.trim().is_empty() or review.product.trim().is_empty() or review.publisher.bytes().len() != 128 or new.archive.bytes().len() != 64 {
            return err("产品、来源、版本或数据格式不完整。")
        }
        if review.action == "install" {
            if review.previous.is_some() or review.revision != 0 or not review.operation.is_empty() or not review.proposal.is_empty() {
                return err("首次安装不能带入旧操作。")
            }
        } else {
            if not [
                "apply",
                "rollback",
            ].contains(
                review.action,
            ) or review.operation.trim().is_empty() or review.revision <= 0 or review.proposal.bytes().len() != 64 {
                return err("更新操作或修订无效。")
            }
            const old = review.previous else {
                return err("缺少已装版本。")
            }
            check_pair(previous: old, candidate: new)?
        }
        const ticket = encode.hex(hash.sha256(json.encode(review).bytes()))
        return ok(Consent {
            ticket: ticket,
            config: json.encode([review.product, new.version, new.archive, review.operation]),
        })
    }

    /// 处理一次明确的确认。每步重新读取并核对，不重发未知结果。
    /// operation: 受信提案的操作名
    /// revision: 用户刚确认的起始修订
    /// rollback: 是否要求放弃候选或恢复原版本
    tool execute(
        operation: String,
        revision: I64,
        rollback: Bool,
    ) -> Result[Journey, UpdateProblem] uses fire {
        var shown = observe(operation: operation, rollback: rollback)?
        if shown.state.revision != revision {
            return err(UpdateProblem.refresh)
        }
        var actions: List[slots.Next] = []
        while actions.len() <= 8 {
            const next = shown.action
            if next == slots.Next.inspect {
                return err(UpdateProblem.inspect)
            }
            if next == slots.Next.finished or next == slots.Next.probe or next == slots.Next.prompt {
                return ok(Journey { state: shown.state, actions: actions, next: next })
            }
            const updated = fire advance(shown)?
                compensate none
            actions.push(next)
            set shown = observe(operation: operation, rollback: rollback)?
            if shown.state != updated {
                return err(UpdateProblem.refresh)
            }
        }
        return err(UpdateProblem.inspect)
    }
}
