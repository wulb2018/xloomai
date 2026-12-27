use std.fs
use std.jobs
use std.json
use std.os
use std.system
use std.text
use std.time

/// 同一回执中的事件和游标必须能从头重放。仅用于短任务。
pub record JobArchive {
    version: I64
    progress: jobs.Progress
    events: List[jobs.Update]
}

/// 发布失败也可能已替换目标，保留原始证据供调用方核对。
pub choice ArchiveError {
    storage(cause: fs.FsErr)
    host(cause: system.SystemErr)
    invalid
    changed
    full
    short_write(completed: I64)
    publish_failed(cause: os.PublishFailure)
}

/// ready 表示已接收终态，仍须核对持久性后显式确认。
pub choice Transfer {
    waiting
    stored(evidence: os.Publication)
    review
    ready
    done
}

fn (recorded: JobArchive) consistent() -> Bool {
    const saved = recorded.progress
    const k = saved.lease
    if recorded.version != 2 or saved.acknowledged or saved.sequence != recorded.events.len() or saved.sequence > 128 or k.caller.is_empty() or k.supervisor.is_empty() or k.generation <= 0 or k.task.trim().is_empty() or k.operation.trim().is_empty() {
        return false
    }
    var replay = jobs.Progress {
        lease: k,
        sequence: 0,
        phase: jobs.Phase.reserved,
        acknowledged: false,
    }
    for event in recorded.events {
        if replay.phase == jobs.Phase.uncertain or not replay.accept(event) {
            return false
        }
    }
    return replay == saved
}

/// 由可信主控在私有目录写入。程序由宿主按任务键放行。
pub record JobPlan {
    version: I64
    task: String
    operation: String
    args: List[String]
    timeout_ms: I64
    directory_key: Option[String]
}

/// 登记失败时不尝试其他程序或自动更换操作号。
pub choice DispatchError {
    archive(cause: ArchiveError)
    busy
    conflict
    start_failed(cause: system.ProcessFailure)
}

fn filename(name: String, windows: Bool) -> os.OsString {
    if windows {
        return os.wide(name)
    }
    return os.OsString.linux(name.bytes())
}

fn (plan: JobPlan) intent(windows: Bool) -> Result[jobs.Intent, ArchiveError] {
    if (
        plan.version != 1
        and plan.version != 2
    ) or plan.task.trim().is_empty() or plan.operation.trim().is_empty() or plan.timeout_ms < 1 or plan.timeout_ms > 9223372036854 {
        return err(ArchiveError.invalid)
    }
    var args: List[os.OsString] = []
    // v2 首项专存 Windows 系统目录，不传给子进程的命令行。v1 仍为空环境。
    var variables: List[os.Variable] = []
    if plan.version == 2 and (not windows or plan.args.len() < 2 or plan.args[0].is_empty()) {
        return err(ArchiveError.invalid)
    }
    for arg in plan.args {
        if plan.version == 2 and variables.is_empty() {
            variables.push(os.Variable { name: os.wide("SystemRoot"), value: some(os.wide(arg)) })
        } else {
            args.push(filename(name: arg, windows: windows))
        }
    }
    const request = os.Spawn {
        args: args,
        environment: variables,
        directory_key: plan.directory_key,
        transport: os.Transport.pipes,
        containment: os.Containment.group,
        limit: time.from_ns(plan.timeout_ms * 1000000),
        capacity: 65536,
    }
    if not request.valid(windows) {
        return err(ArchiveError.invalid)
    }
    return ok(
        jobs.Intent {
            task: plan.task,
            operation: plan.operation,
            request: request,
            lifetime: jobs.Lifetime.supervised,
        },
    )
}

/// 由可信主控从当前项目、会话和模型配置取得。仅用不含密钥的稳定标识。
pub record Recipient {
    project: String
    conversation: String
    provider: String
    model: String
}

/// 交付身份覆盖完整登记、目标和终态游标。不同代不得共用确认。
pub record Notice {
    recipient: Recipient
    result: jobs.Progress
}

/// 查看时只向本机展示双路输出，接续时返回的 output 为空。
pub record TerminalView {
    notice: Notice
    output: String
}

fn channel_view(name: String, parts: List[Bytes], cut: Bool) -> String {
    const data = Bytes.join(parts)
    var raw = data
    var label = "\{name} · \{data.len()} 字节"
    if data.len() > 65536 {
        set raw = data.slice(start: 0, end: 65536)
        set label = "\{label} · 仅显示前 65536 字节"
    }
    if cut {
        set label = "\{label} · 已截断"
    }
    const decoded = text.decode(raw) else {
        return "\{label} · 非完整 UTF-8，已替换无效字节\n\{text.decode_lossy(raw)}"
    }
    return "\{label}\n\{decoded}"
}

fn terminal_output(saved: JobArchive, exit: os.Completion) -> Result[String, ArchiveError] {
    var out: List[Bytes] = []
    var errors: List[Bytes] = []
    for event in saved.events {
        match event.channel {
            some(stdout) => {
                out.push(event.payload)
            }
            some(stderr) => {
                errors.push(event.payload)
            }
            some(terminal) => {
                return err(ArchiveError.invalid)
            }
            none => {}
        }
    }
    const status = match exit.status {
        exited(code) => "退出码 \{code}"
        signaled(number) => "信号 \{number}"
        unknown => "退出状态未知"
    }
    const reason = match exit.reason {
        some(requested) => " · 已请求停止"
        some(deadline) => " · 已超时"
        some(revoked) => " · 已撤权"
        some(cancelled) => " · 已取消"
        some(released) => " · 已释放"
        some(failed) => " · 监督失败"
        none => ""
    }
    const a = channel_view(name: "stdout", parts: out, cut: exit.out_cut)
    const b = channel_view(name: "stderr", parts: errors, cut: exit.err_cut)
    return ok("\{saved.progress.lease.task} · \{status}\{reason}\n\n\{a}\n\n\{b}\n")
}

/// claimed 必须先保存再交付。review 表示先前认领后未收到业务回执。
pub choice Handoff {
    waiting
    claimed(notice: Notice)
    review
    delivered
}

/// 持有任务锁期间核实出的唯一后续操作。接续不携带命令与输出。
pub choice NoticeStep {
    show_local(notice: Notice, message: String)
    post_missing(notice: Notice, message: String, checkpoint: Bool)
    send_result(notice: Notice)
}

/// 兼容由嵌入方提供时钟的单步接口。返回下次等待时间或待保存的通知。
pub choice WatchStep {
    poll(after_ms: I64)
    seal(notice: Notice)
}

// 只活在本次登记的实例里。重开后不根据磁盘进度推断是否要启动。
choice TaskMode {
    manual
    worker
    recovered
    closed
}

record Watch {
    windows: Bool
    elapsed_ms: I64
    sequence: I64
    stopping: Bool
}

fn visible_archive(result: Result[Transfer, ArchiveError]) -> Result[Unit, ArchiveError] {
    match result {
        ok(stored(_)) => {}
        err(publish_failed(issue)) => {
            // Windows 上目录刷新可能失败。调用方须重读并核对，不能确认删除监督日志。
            const proof = issue.evidence
            if proof.visible != some(true) or not proof.file_synced or proof.directory_synced {
                return err(ArchiveError.publish_failed(issue))
            }
        }
        err(reason) => {
            return err(reason)
        }
        _ => {
            return err(ArchiveError.changed)
        }
    }
    return ok(())
}

/// 独占短任务的回执目录。只在受信的 IDE 主控中绑定，不提供给模型。
strand Archive @1 {
    need receipts: fs.Folder@1
    need files: os.Files@1
    need supervisor: jobs.Supervisor@1

    // 每根线绑定一次登记。切换任务必须显式更换实例。
    keep pinned: Option[jobs.Lease] = none

    keep approved: Option[JobPlan] = none

    var prepared_here: Bool = false
    var watch: Option[Watch] = none
    var mode: TaskMode = TaskMode.manual
    var origin_ns: Option[I64] = none
    keep destination: Option[Recipient] = none
    keep offered: Option[Notice] = none
    keep received: Bool = false

    /// 仅允许在已登记而未启动时绑定。重连时只能复核原接收方。
    tool route(expected: jobs.Lease, recipient: Recipient) -> Result[Bool, ArchiveError] {
        hold {
            if mode != TaskMode.manual {
                return err(ArchiveError.changed)
            }
            return bind_recipient(expected: expected, recipient: recipient)
        }
    }

    fn valid_recipient(recipient: Recipient) -> Bool {
        for key in [
            recipient.project,
            recipient.conversation,
            recipient.provider,
            recipient.model,
        ] {
            if key.trim().is_empty() or key.bytes().len() > 1024 {
                return false
            }
        }
        return true
    }

    fn bind_recipient(expected: jobs.Lease, recipient: Recipient) -> Result[Bool, ArchiveError] {
        if not prepared_here or pinned != some(expected) or approved.is_none() {
            return err(ArchiveError.changed)
        }
        if not valid_recipient(recipient) {
            return err(ArchiveError.invalid)
        }
        const saved = read_saved()?
        const live = verify(saved)?
        if live.lease != expected {
            return err(ArchiveError.changed)
        }
        if destination.is_some() {
            return ok(destination == some(recipient))
        }
        if live.acknowledged or live.sequence != 0 or live.phase != jobs.Phase.reserved {
            return ok(false)
        }
        set destination = copy(some(recipient))
        return ok(true)
    }

    /// 对同一接收方最多交出一次终态，不自动把命令输出交给模型。
    tool take_notice(expected: jobs.Lease, recipient: Recipient) -> Result[Handoff, ArchiveError] {
        hold {
            if mode != TaskMode.manual {
                return err(ArchiveError.changed)
            }
            return offer_notice(expected: expected, recipient: recipient)
        }
    }

    fn offer_notice(expected: jobs.Lease, recipient: Recipient) -> Result[Handoff, ArchiveError] {
        if pinned != some(expected) or destination != some(recipient) {
            return err(ArchiveError.changed)
        }
        const saved = read_saved()?
        const live = verify(saved)?
        const p = saved.progress
        if live.lease != expected {
            return err(ArchiveError.changed)
        }
        const notice = Notice { recipient: recipient, result: p }
        if offered.is_some() {
            if offered != some(notice) {
                return err(ArchiveError.changed)
            }
            if received {
                return ok(Handoff.delivered)
            }
            return ok(Handoff.review)
        }
        if live.acknowledged or live.phase == jobs.Phase.uncertain {
            return ok(Handoff.review)
        }
        match p.phase {
            completed(_) => {}
            _ => {
                return ok(Handoff.waiting)
            }
        }
        if live != p or read_saved()? != saved {
            return err(ArchiveError.changed)
        }
        set offered = copy(some(notice))
        return ok(Handoff.claimed(notice))
    }

    /// 只核对曾经封存的未交付终态，不领取新通知，不确认收件。
    tool review_notice(expected: jobs.Lease, recipient: Recipient) -> Result[Notice, ArchiveError] {
        hold {
            if received {
                return err(ArchiveError.changed)
            }
            const checked = terminal_view(
                expected: expected,
                recipient: recipient,
                include_output: false,
            )?
            return ok(checked.notice)
        }
    }

    /// 原接收方明确核实缺失通知。只补读已完成的监督记录，不启动或确认任务。
    /// expected: 重新登记时核对过的原任务身份
    /// recipient: 原项目、会话、配置代和模型
    /// windows: 按原平台核对意图和文件名
    tool restore_notice(
        expected: jobs.Lease,
        recipient: Recipient,
        windows: Bool,
    ) -> Result[Notice, ArchiveError] uses fire {
        hold {
            if mode == TaskMode.worker or mode == TaskMode.closed {
                return err(ArchiveError.changed)
            }
            const result = fire restore_seal(
                expected: expected,
                recipient: recipient,
                windows: windows,
            )
                compensate none
            return result
        }
    }

    /// 受信桌面在任务锁内重新采样。只在明确复核、原件缺失且无失败标记时尝试补档。
    /// expected: 任务和监督者身份
    /// recipient: 本次确认的接收方
    /// action: 由 Studio 核实的 restore、review、output 或 resume
    /// windows: 按原平台核对任务意图
    /// present: 外部通知是否存在。宿主仍须逐字段比对原件
    /// failed: 监督者是否留下失败标记
    tool desktop_notice(
        expected: jobs.Lease,
        recipient: Recipient,
        action: String,
        windows: Bool,
        present: Bool,
        failed: Bool,
    ) -> Result[NoticeStep, ArchiveError] uses fire {
        hold {
            if mode == TaskMode.worker or mode == TaskMode.closed {
                return err(ArchiveError.changed)
            }
            const review_only = action == "restore" or action == "review"
            const inspect = action == "output"
            if not review_only and not inspect and action != "resume" {
                return err(ArchiveError.invalid)
            }
            if (review_only and received) or (not review_only and (not present or failed)) {
                return err(ArchiveError.changed)
            }
            const checkpoint = action == "restore" and not present and not failed
            if checkpoint {
                fire restore_seal(expected: expected, recipient: recipient, windows: windows)?
                    compensate none
            }
            const terminal = terminal_view(
                expected: expected,
                recipient: recipient,
                include_output: inspect,
            )?
            if inspect {
                return ok(NoticeStep.show_local(notice: terminal.notice, message: terminal.output))
            }
            if action == "resume" {
                return ok(NoticeStep.send_result(notice: terminal.notice))
            }
            const status = match present {
                true => "终态一致"
                false => "已补回终态"
            }
            const report = "\{expected.task} · \{status}。未执行命令，未发送通知。可用 /常驻输出 查看。"
            if present {
                return ok(NoticeStep.show_local(notice: terminal.notice, message: report))
            }
            return ok(
                NoticeStep.post_missing(
                    notice: terminal.notice,
                    message: report,
                    checkpoint: checkpoint,
                ),
            )
        }
    }

    fn restore_seal(
        expected: jobs.Lease,
        recipient: Recipient,
        windows: Bool,
    ) -> Result[Notice, ArchiveError] uses fire {
        if not prepared_here or received or pinned != some(expected) or destination != some(
            recipient,
        ) {
            return err(ArchiveError.changed)
        }
        if offered.is_some() {
            const checked = terminal_view(
                expected: expected,
                recipient: recipient,
                include_output: false,
            )?
            return ok(checked.notice)
        }
        const input = plan()?
        if approved != some(input) {
            return err(ArchiveError.changed)
        }
        const saved = read_saved()?
        const live = verify(saved)?
        if live.recover(
            intent: input.intent(windows)?,
            current: expected,
        ) != jobs.Recovery.deliver {
            return err(ArchiveError.changed)
        }
        if saved.progress != live {
            const complete = catch_up(saved: saved, live: live)?
            const result = fire store_archive(windows: windows, saved: saved, next: complete)
                compensate none
            visible_archive(result)?
        }
        const current = read_saved()?
        if current.progress != live or verify(
            current,
        )? != live or plan()? != input or read_saved()? != current {
            return err(ArchiveError.changed)
        }
        const notice = Notice { recipient: recipient, result: live }
        set offered = copy(some(notice))
        return ok(notice)
    }

    // 先核对整段缺失记录，再一次替换短任务回执。中途有缺口时不推进游标。
    fn catch_up(saved: JobArchive, live: jobs.Progress) -> Result[JobArchive, ArchiveError] {
        if live.sequence > 128 {
            return err(ArchiveError.full)
        }
        var cursor = saved.progress
        var events = saved.events
        var bytes: I64 = 0
        while cursor.sequence < live.sequence {
            const found = supervisor.next(
                lease: cursor.lease,
                sequence: cursor.sequence,
                timeout_ms: 0,
            ) else |why| {
                return err(ArchiveError.host(why))
            }
            const event = found else {
                return err(ArchiveError.changed)
            }
            set bytes = bytes + event.payload.len()
            // 每路 64 KiB 是未读缓冲容量，已经消费的多段输出可能更多。
            if bytes > 1048576 {
                return err(ArchiveError.full)
            }
            if cursor.phase == jobs.Phase.uncertain or not cursor.accept(event) {
                return err(ArchiveError.changed)
            }
            events.push(event)
        }
        if cursor != live {
            return err(ArchiveError.changed)
        }
        return ok(JobArchive { version: 2, progress: cursor, events: events })
    }

    /// 只读核对已封存的通知。不能用查看操作领取此前未交接的结果。
    tool inspect_notice(
        expected: jobs.Lease,
        recipient: Recipient,
        include_output: Bool,
    ) -> Result[TerminalView, ArchiveError] {
        hold {
            return terminal_view(
                expected: expected,
                recipient: recipient,
                include_output: include_output,
            )
        }
    }

    fn terminal_view(
        expected: jobs.Lease,
        recipient: Recipient,
        include_output: Bool,
    ) -> Result[TerminalView, ArchiveError] {
        if not prepared_here or pinned != some(expected) or destination != some(recipient) {
            return err(ArchiveError.changed)
        }
        const notice = offered else {
            return err(ArchiveError.changed)
        }
        const saved = read_saved()?
        const live = verify(saved)?
        if notice.recipient != recipient or notice.result != saved.progress or live.lease != expected or live.sequence != saved.progress.sequence or (
            live.acknowledged
            and not received
        ) or read_saved()? != saved {
            return err(ArchiveError.changed)
        }
        const exit = match saved.progress.phase {
            completed(result) => result
            _ => {
                return err(ArchiveError.changed)
            }
        }
        var output = ""
        if include_output {
            set output = terminal_output(saved: saved, exit: exit)?
        }
        return ok(TerminalView { notice: notice, output: output })
    }

    /// 接收端已按完整通知持久入账才可调用。迟到或跨任务回执无效。
    tool accept_notice(expected: Notice) -> Result[Bool, ArchiveError] {
        hold {
            if mode == TaskMode.worker or mode == TaskMode.closed {
                return err(ArchiveError.changed)
            }
            if offered != some(expected) or destination != some(
                expected.recipient,
            ) or pinned != some(
                expected.result.lease,
            ) {
                return ok(false)
            }
            const saved = read_saved()?
            const live = verify(saved)?
            if saved.progress != expected.result or live.sequence != expected.result.sequence or (
                live.acknowledged
                and not received
            ) {
                return err(ArchiveError.changed)
            }
            set received = true
            return ok(true)
        }
    }

    fn plan() -> Result[JobPlan, ArchiveError] {
        if receipts.can_write() {
            return err(ArchiveError.invalid)
        }
        const raw = receipts.read(path: "intent.json", start: 0, len: 65537) else |e| {
            return err(ArchiveError.storage(e))
        }
        if raw.len() > 65536 {
            return err(ArchiveError.full)
        }
        const source = text.decode(raw) else {
            return err(ArchiveError.invalid)
        }
        const parsed = json.decode_strict[JobPlan](source) else {
            return err(ArchiveError.invalid)
        }
        return ok(parsed)
    }

    fn previous() -> Result[Option[JobArchive], ArchiveError] {
        const saved = read_saved() else |e| {
            match e {
                storage(cause) => {
                    match cause {
                        missing(_) => {
                            return ok(none)
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            return err(e)
        }
        return ok(some(saved))
    }

    /// 只登记和恢复，不启动。先把初始回执独占写入，再允许显式启动。
    tool prepare(windows: Bool) -> Result[jobs.Progress, DispatchError] uses fire {
        hold {
            if mode != TaskMode.manual {
                return err(DispatchError.conflict)
            }
            const result = fire prepare_registration(windows)
                compensate none
            return result
        }
    }

    fn prepare_registration(windows: Bool) -> Result[jobs.Progress, DispatchError] uses fire {
        set prepared_here = false
        const answer = fire register(windows)
            compensate none
        set prepared_here = answer.is_ok()
        return answer
    }

    /// 受信启动器已独占任务并核实目录。新登记必须先保存返回的登记及接收方，才能开始推进。
    /// fresh: 仅限新建监督日志和私有回执目录。恢复只能复核已保存的登记和接收方。
    tool open_task(
        windows: Bool,
        recipient: Recipient,
        fresh: Bool,
    ) -> Result[jobs.Lease, DispatchError] uses fire {
        hold {
            if prepared_here or mode != TaskMode.manual or watch.is_some() {
                return err(DispatchError.conflict)
            }
            if not valid_recipient(recipient) {
                return err(DispatchError.archive(ArchiveError.invalid))
            }
            if fresh {
                if pinned.is_some() or approved.is_some() or destination.is_some() or offered.is_some() or received {
                    return err(DispatchError.conflict)
                }
            } else if pinned.is_none() or approved.is_none() or destination != some(
                recipient,
            ) or staged_order.is_some() {
                return err(DispatchError.conflict)
            }
            set mode = TaskMode.closed
            const live = fire prepare_registration(windows)?
                compensate none
            if fresh != watch.is_some() {
                set watch = none
                return err(DispatchError.conflict)
            }
            const bound = bind_recipient(expected: live.lease, recipient: recipient) else |why| {
                set watch = none
                return err(DispatchError.archive(why))
            }
            if not bound {
                set watch = none
                return err(DispatchError.conflict)
            }
            if fresh {
                set mode = TaskMode.worker
            } else {
                set mode = TaskMode.recovered
            }
            return ok(live.lease)
        }
    }

    // 只在新监督进程装配一次。保存仍沿用 approved，恢复不需要新建计划。
    var staged_order: Option[JobPlan] = none

    /// 从核对过的命令和本机环境独立重建计划。宿主仅将返回文本独占发布至 intent.json。
    /// fingerprint: 发起窗口核对名额和命令后传来的计划摘要。不能据此授权启动。
    tool desktop_intent(
        task: String,
        command: String,
        system_root: String,
        fingerprint: Bytes,
    ) -> Result[String, String] {
        hold {
            if mode != TaskMode.manual or approved.is_some() or pinned.is_some() or prepared_here or staged_order.is_some() {
                return err("此监督者已绑定任务。")
            }
            const order = desktop_order(task: task, command: command, system_root: system_root)?
            if order.fingerprint != fingerprint {
                return err("常驻任务计划已变更。")
            }
            set staged_order = copy(some(order.plan))
            return ok(order.encoded)
        }
    }

    fn register(windows: Bool) -> Result[jobs.Progress, DispatchError] uses fire {
        const input = plan() else |e| {
            return err(DispatchError.archive(e))
        }
        if staged_order.is_some() and (not windows or staged_order != some(input)) {
            return err(DispatchError.conflict)
        }
        const request = input.intent(windows) else |e| {
            return err(DispatchError.archive(e))
        }
        if approved.is_some() and approved != some(input) {
            return err(DispatchError.conflict)
        }
        const old = previous() else |e| {
            return err(DispatchError.archive(e))
        }
        match old {
            some(recorded) => {
                if not recorded.progress.lease.matches(request) {
                    return err(DispatchError.conflict)
                }
                match verify(recorded) {
                    err(why) => {
                        return err(DispatchError.archive(why))
                    }
                    ok(_) => {}
                }
            }
            none => {
                if pinned.is_some() {
                    return err(DispatchError.conflict)
                }
            }
        }
        const reply = fire supervisor.claim(request)
            compensate none
        const claim = reply else |e| {
            return err(DispatchError.archive(ArchiveError.host(e)))
        }
        const lease = match claim {
            granted(id) => id
            existing(id) => id
            busy => {
                return err(DispatchError.busy)
            }
            conflict => {
                return err(DispatchError.conflict)
            }
        }
        if not lease.matches(request) or (pinned.is_some() and pinned != some(lease)) {
            return err(DispatchError.conflict)
        }
        const latest = supervisor.inspect(lease) else |e| {
            return err(DispatchError.archive(ArchiveError.host(e)))
        }
        if latest.lease != lease {
            return err(DispatchError.conflict)
        }
        if old.is_none() {
            if latest.sequence != 0 or latest.acknowledged or latest.phase != jobs.Phase.reserved {
                return err(DispatchError.conflict)
            }
            const data = json.encode(
                JobArchive { version: 2, progress: latest, events: [] },
            ).bytes()
            const seeded = fire seed(windows: windows, data: data)
                compensate none
            const count = seeded else |e| {
                return err(DispatchError.archive(ArchiveError.host(e)))
            }
            if count != data.len() {
                return err(DispatchError.archive(ArchiveError.short_write(count)))
            }
        }
        const saved = read_saved() else |e| {
            return err(DispatchError.archive(e))
        }
        const current = plan() else |e| {
            return err(DispatchError.archive(e))
        }
        if current != input or saved.progress.lease != lease or (
            old.is_some()
            and old != some(saved)
        ) or (
            old.is_none()
            and saved.progress != latest
        ) {
            return err(DispatchError.conflict)
        }
        if pinned.is_none() {
            set pinned = copy(some(lease))
        }
        if approved.is_none() {
            set approved = copy(some(input))
        }
        if old.is_none() and claim == jobs.Claim.granted(lease) {
            set watch = copy(some(Watch {
                windows: windows,
                elapsed_ms: 0,
                sequence: -1,
                stopping: false,
            }))
        }
        return ok(latest)
    }

    fn seed(windows: Bool, data: Bytes) -> Result[I64, system.SystemErr] uses fire {
        const path = os.Relative { names: [filename(name: "archive.json", windows: windows)] }
        const options = os.OpenOptions {
            target: os.FileTarget.child(path),
            creation: os.Creation.exclusive,
            access: os.Access.update,
            sparse: false,
        }
        resource f = fire files.open(options)?
            compensate none
        const written = fire files.write(id: f, data: data)
            compensate none
        const count = written else |why| {
            files.close(f)
            return err(why)
        }
        const sync_result = fire files.sync(id: f, level: os.Sync.full)
            compensate none
        files.close(f)
        sync_result?
        return ok(count)
    }

    /// 仅供持有独占任务锁且已保存登记的监督进程驱动。重连不能取得启动资格。
    /// elapsed_ms: 可信宿主提供的单调经过时间，毫秒
    /// stop: 宿主在当前任务目录观察到的停止标记
    tool supervise(
        expected: jobs.Lease,
        recipient: Recipient,
        elapsed_ms: I64,
        stop: Bool,
    ) -> Result[WatchStep, DispatchError] uses fire {
        hold {
            if mode != TaskMode.manual {
                return err(DispatchError.conflict)
            }
            const result = fire step_task(
                expected: expected,
                recipient: recipient,
                elapsed_ms: elapsed_ms,
                stop: stop,
                timeout_ms: 0,
            )
                compensate none
            return result
        }
    }

    /// 新监督者已持锁并保存登记。一次至多归档一条事件，交还临时内存后立即续调。
    /// none 表示继续，some 只交付已封存的通知。不接受外部时长、接收方或登记号。
    /// stop: 可信提供方本轮采集的停止标记，不开放任务目录。
    tool drive_task(stop: Bool) -> Result[Option[Notice], DispatchError] uses fire {
        hold {
            if mode != TaskMode.worker {
                return err(DispatchError.conflict)
            }
            // 只在确定还能推进时再开放。错误、中断、终态均不重试。
            set mode = TaskMode.closed
            const expected = pinned else {
                return err(DispatchError.conflict)
            }
            const recipient = destination else {
                return err(DispatchError.conflict)
            }
            const now = time.to_ns(time.monotonic())
            const start = origin_ns.unwrap_or(now)
            if now < start or start < 0 {
                set watch = none
                return err(DispatchError.conflict)
            }
            set origin_ns = some(start)
            const result = fire step_task(
                expected: expected,
                recipient: recipient,
                elapsed_ms: (now - start) / 1000000,
                stop: stop,
                timeout_ms: 150,
            )?
                compensate none
            match result {
                poll(_) => {
                    set mode = TaskMode.worker
                    return ok(none)
                }
                seal(notice) => {
                    return ok(some(notice))
                }
            }
        }
    }

    fn step_task(
        expected: jobs.Lease,
        recipient: Recipient,
        elapsed_ms: I64,
        stop: Bool,
        timeout_ms: I64,
    ) -> Result[WatchStep, DispatchError] uses fire {
        hold {
            const current = watch else {
                return err(DispatchError.conflict)
            }
            const input = approved else {
                return err(DispatchError.conflict)
            }
            if not prepared_here or pinned != some(expected) or destination != some(
                recipient,
            ) or received or offered.is_some() or elapsed_ms < current.elapsed_ms {
                return err(DispatchError.conflict)
            }
            // 只有每一步确知完成才交还后续执行资格。启动或发布结果不明时不重试。
            set watch = none
            var state = current
            if elapsed_ms > input.timeout_ms + 60000 {
                return err(DispatchError.conflict)
            }
            set state.elapsed_ms = elapsed_ms
            if state.sequence < 0 {
                if stop {
                    return err(DispatchError.conflict)
                }
                const started = fire start_once(expected)?
                    compensate none
                if not started {
                    return err(DispatchError.conflict)
                }
                set state.sequence = 0
            } else if stop and not state.stopping {
                fire request_stop(expected)?
                    compensate none
                set state.stopping = true
            }
            const result = fire ingest(
                windows: state.windows,
                position: some(state.sequence),
                timeout_ms: timeout_ms,
            )
                compensate none
            match result {
                ok(waiting) => {
                    set watch = copy(some(state))
                    return ok(WatchStep.poll(150))
                }
                ok(ready) => {
                    const receipt = offer_notice(
                        expected: expected,
                        recipient: recipient,
                    ) else |e| {
                        return err(DispatchError.archive(e))
                    }
                    match receipt {
                        claimed(notice) => {
                            return ok(WatchStep.seal(notice))
                        }
                        _ => {
                            return err(DispatchError.conflict)
                        }
                    }
                }
                _ => {}
            }
            match visible_archive(result) {
                err(why) => {
                    return err(DispatchError.archive(why))
                }
                ok(_) => {}
            }
            const next = checked_snapshot() else |e| {
                return err(DispatchError.archive(e))
            }
            if next.progress.lease != expected or next.progress.sequence != state.sequence + 1 {
                return err(DispatchError.conflict)
            }
            set state.sequence = next.progress.sequence
            set watch = copy(some(state))
            return ok(WatchStep.poll(0))
        }
    }

    /// 仅经可信主控明确批准的首次启动。其他阶段均不重放。
    tool begin(expected: jobs.Lease) -> Result[Bool, DispatchError] uses fire {
        hold {
            if mode != TaskMode.manual {
                return err(DispatchError.conflict)
            }
            const result = fire start_once(expected)
                compensate none
            return result
        }
    }

    fn start_once(expected: jobs.Lease) -> Result[Bool, DispatchError] uses fire {
        if not prepared_here or approved.is_none() or pinned != some(expected) {
            return err(DispatchError.conflict)
        }
        const saved = read_saved() else |e| {
            return err(DispatchError.archive(e))
        }
        if saved.progress.lease != expected {
            return err(DispatchError.conflict)
        }
        const live = verify(saved) else |e| {
            return err(DispatchError.archive(e))
        }
        if live.sequence != 0 or live.phase != jobs.Phase.reserved or live.acknowledged {
            return ok(false)
        }
        const current = plan() else |e| {
            return err(DispatchError.archive(e))
        }
        if approved != some(current) {
            return err(DispatchError.conflict)
        }
        const started = fire supervisor.start(expected)
            compensate none
        match started {
            ok(_) => {
                return ok(true)
            }
            err(why) => {
                return err(DispatchError.start_failed(why))
            }
        }
    }

    /// 向同一登记请求停止。返回 true 只表示已递交，结局仍由 advance 读取。
    tool cancel(expected: jobs.Lease) -> Result[Bool, DispatchError] uses fire {
        hold {
            if mode != TaskMode.manual {
                return err(DispatchError.conflict)
            }
            const result = fire request_stop(expected)
                compensate none
            return result
        }
    }

    fn request_stop(expected: jobs.Lease) -> Result[Bool, DispatchError] uses fire {
        if approved.is_none() or pinned != some(expected) {
            return err(DispatchError.conflict)
        }
        const live = supervisor.inspect(expected) else |e| {
            return err(DispatchError.archive(ArchiveError.host(e)))
        }
        if live.lease != expected {
            return err(DispatchError.conflict)
        }
        match live.phase {
            completed(_) => {
                return ok(false)
            }
            uncertain => {
                return err(DispatchError.conflict)
            }
            _ => {}
        }
        const stopped = fire supervisor.stop(expected)
            compensate none
        match stopped {
            ok(_) => {
                return ok(true)
            }
            err(why) => {
                return err(DispatchError.archive(ArchiveError.host(why)))
            }
        }
    }

    fn read_saved() -> Result[JobArchive, ArchiveError] {
        if receipts.can_write() {
            return err(ArchiveError.invalid)
        }
        const raw = receipts.read(path: "archive.json", start: 0, len: 1048577) else |why| {
            return err(ArchiveError.storage(why))
        }
        if raw.len() > 1048576 {
            return err(ArchiveError.full)
        }
        const content = text.decode(raw) else {
            return err(ArchiveError.invalid)
        }
        const saved = json.decode_strict[JobArchive](content) else {
            return err(ArchiveError.invalid)
        }
        if not saved.consistent() {
            return err(ArchiveError.invalid)
        }
        return ok(saved)
    }

    /// 重新检查已保存的每一段内容。监督者确认后可能已回收事件。
    fn verify(saved: JobArchive) -> Result[jobs.Progress, ArchiveError] {
        const p = saved.progress
        if pinned.is_some() and pinned != some(p.lease) {
            return err(ArchiveError.changed)
        }
        const live = supervisor.inspect(p.lease) else |why| {
            return err(ArchiveError.host(why))
        }
        if live.lease != p.lease or live.sequence < p.sequence or (
            live.sequence == p.sequence
            and live.phase != p.phase
        ) {
            return err(ArchiveError.changed)
        }
        if pinned.is_none() {
            set pinned = copy(some(p.lease))
        }
        if live.acknowledged {
            match p.phase {
                completed(_) => {
                    if live.sequence == p.sequence {
                        return ok(live)
                    }
                }
                _ => {}
            }
            return err(ArchiveError.changed)
        }
        for event in saved.events {
            const found = supervisor.next(
                lease: p.lease,
                sequence: event.sequence - 1,
                timeout_ms: 0,
            ) else |why| {
                return err(ArchiveError.host(why))
            }
            if found != some(event) {
                return err(ArchiveError.changed)
            }
        }
        return ok(live)
    }

    /// 核对当前完整回执，交给可信接收端。确认后只能依赖本地目录的完整性。
    tool snapshot() -> Result[JobArchive, ArchiveError] {
        hold {
            return checked_snapshot()
        }
    }

    fn checked_snapshot() -> Result[JobArchive, ArchiveError] {
        const saved = read_saved()?
        verify(saved)?
        if read_saved()? != saved {
            return err(ArchiveError.changed)
        }
        return ok(saved)
    }

    /// 每次至多吸收一个事件，平台参数只决定固定文件名的编码。
    tool advance(windows: Bool) -> Result[Transfer, ArchiveError] uses fire {
        hold {
            if mode != TaskMode.manual {
                return err(ArchiveError.changed)
            }
            const report = fire ingest(windows: windows, position: none, timeout_ms: 0)
                compensate none
            return report
        }
    }

    fn ingest(
        windows: Bool,
        position: Option[I64],
        timeout_ms: I64,
    ) -> Result[Transfer, ArchiveError] uses fire {
        const saved = read_saved()?
        if position.is_some() and position != some(saved.progress.sequence) {
            return err(ArchiveError.changed)
        }
        const live = verify(saved)?
        const p = saved.progress
        if live.acknowledged {
            return ok(Transfer.done)
        }
        match p.phase {
            completed(_) => {
                if live.sequence != p.sequence {
                    return err(ArchiveError.changed)
                }
                return ok(Transfer.ready)
            }
            uncertain => {
                return ok(Transfer.review)
            }
            _ => {}
        }
        const found = supervisor.next(
            lease: p.lease,
            sequence: p.sequence,
            timeout_ms: timeout_ms,
        ) else |why| {
            return err(ArchiveError.host(why))
        }
        const update = found else {
            if live.sequence > p.sequence {
                return err(ArchiveError.changed)
            }
            return ok(Transfer.waiting)
        }
        if saved.events.len() >= 128 or update.payload.len() > 1048576 {
            return err(ArchiveError.full)
        }
        var cursor = p
        if not cursor.accept(update) {
            return err(ArchiveError.changed)
        }
        var events = saved.events
        events.push(update)
        const next = JobArchive { version: 2, progress: cursor, events: events }
        const result = fire store_archive(windows: windows, saved: saved, next: next)
            compensate none
        return result
    }

    fn store_archive(
        windows: Bool,
        saved: JobArchive,
        next: JobArchive,
    ) -> Result[Transfer, ArchiveError] uses fire {
        const data = json.encode(next).bytes()
        if data.len() > 1048576 {
            return err(ArchiveError.full)
        }
        var name = os.OsString.linux("archive.json".bytes())
        if windows {
            set name = os.wide("archive.json")
        }
        const target = os.Relative { names: [name] }
        const options = os.OpenOptions {
            target: os.FileTarget.temporary(os.Relative { names: [] }),
            creation: os.Creation.exclusive,
            access: os.Access.update,
            sparse: false,
        }
        const result = fire stage(options: options, target: target, data: data, saved: saved)
            compensate none
        const attempted = result else |e| {
            return err(ArchiveError.host(e))
        }
        return attempted
    }

    /// 主控在核对完整业务回执和持久性后显式调用，重新校验任务和序号。
    tool confirm(expected: jobs.Progress) -> Result[Bool, ArchiveError] uses fire {
        hold {
            if mode != TaskMode.manual {
                return err(ArchiveError.changed)
            }
            const saved = read_saved()?
            if saved.progress != expected {
                return err(ArchiveError.changed)
            }
            match expected.phase {
                completed(_) => {}
                _ => {
                    return ok(false)
                }
            }
            const live = verify(saved)?
            if live.sequence != expected.sequence or read_saved()? != saved {
                return err(ArchiveError.changed)
            }
            if destination.is_some() and not received {
                return ok(false)
            }
            if not live.acknowledged {
                const ack = fire supervisor.acknowledge(
                    lease: expected.lease,
                    sequence: expected.sequence,
                )
                    compensate none
                match ack {
                    err(why) => {
                        return err(ArchiveError.host(why))
                    }
                    ok(_) => {}
                }
            }
            return ok(true)
        }
    }

    fn stage(
        options: os.OpenOptions,
        target: os.Relative,
        data: Bytes,
        saved: JobArchive,
    ) -> Result[Result[Transfer, ArchiveError], system.SystemErr] uses fire {
        resource f = fire files.open(options)?
            compensate none
        const result = fire files.write(id: f, data: data)
            compensate none
        const count = result else |e| {
            files.close(f)
            return ok(err(ArchiveError.host(e)))
        }
        if count != data.len() {
            files.close(f)
            return ok(err(ArchiveError.short_write(count)))
        }
        const current = read_saved() else |why| {
            files.close(f)
            return ok(err(why))
        }
        if current != saved {
            files.close(f)
            return ok(err(ArchiveError.changed))
        }
        const request = os.Replacement { destination: target, backup: none, durable: true }
        const published = fire files.publish(id: f, request: request)
            compensate none
        files.close(f)
        return ok(match published {
            ok(report) => ok(Transfer.stored(report))
            err(e) => err(ArchiveError.publish_failed(e))
        })
    }
}
