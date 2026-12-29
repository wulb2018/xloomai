// 命令字由同一份受信 X 源码提供给窗口、分派器和主控。按钮不能自行改变含义。
record DesktopCommands {
    clock: String
    confirm: String
    resident: String
    release: String
}

fn desktop_commands() -> DesktopCommands {
    return DesktopCommands {
        clock: "/时钟",
        confirm: "/确认",
        resident: "/确认常驻",
        release: "/启动发行版",
    }
}

// 窗口只给设置线已核实的事实。票据、表单、文件路径和输入原文不参与分派。
record WindowFacts {
    operation: String
    busy: Bool
    current: Bool
    subscribed: Bool
    writing: Bool
    confirm: Bool
    clock: Bool
    attached: Bool
    matching_draft: Bool
    application: Bool
    erase: Bool
}

choice WindowTask {
    ignore_request
    problem(reason: String)
    try_model
    probe_error(reason: String)
    approve(once: Bool)
    subscribe
    repeat_menu
    credential(erase: Bool)
    answer_draft
    observation
    page_request
    reopen
    rebuild
    edit_model
    send_input(application: Bool)
}

record WindowDecision {
    cancel_probe: Bool
    clear_offer: Bool
    task: WindowTask
}

fn window_decision(facts: WindowFacts) -> WindowDecision {
    const op = facts.operation
    const edit = ["save", "removeModel", "forget", "rebuildSettings"].contains(op)
    var task = WindowTask.ignore_request
    var discard = true
    if op == "probe" {
        set discard = false
        set task = WindowTask.try_model
        if facts.busy {
            set task = WindowTask.probe_error(reason: "请等待当前操作结束。")
        }
    } else if edit and not facts.current {
        set discard = false
        set task = WindowTask.problem(reason: "设置页面已过期，请重新打开设置。")
    } else if not facts.busy {
        if op == "rememberListing" {
            set discard = false
            set task = WindowTask.approve(once: false)
        } else if op == "submit" {
            if facts.writing and facts.confirm and not facts.application {
                if facts.attached {
                    set task = WindowTask.problem(reason: "写入确认不能附带文件，请重新申请。")
                } else {
                    set discard = false
                    set task = WindowTask.approve(once: true)
                }
            } else {
                set discard = facts.application or facts.attached or not facts.clock
                set task = WindowTask.send_input(application: facts.application)
            }
        } else if op == "init" {
            set task = WindowTask.subscribe
            if facts.subscribed {
                set task = WindowTask.repeat_menu
            }
        } else if op == "vault" {
            set task = WindowTask.credential(erase: facts.erase)
        } else if op == "chooseDraft" and facts.matching_draft {
            set task = WindowTask.answer_draft
        } else if op == "observed" {
            set task = WindowTask.observation
        } else if op == "page" {
            set task = WindowTask.page_request
        } else if op == "resume" {
            set task = WindowTask.reopen
        } else if op == "rebuildSettings" {
            set task = WindowTask.rebuild
        } else if edit {
            set task = WindowTask.edit_model
        }
    }
    return WindowDecision { cancel_probe: edit or op == "probe", clear_offer: discard, task: task }
}

// 主控回执只有一种用途。没有页面正文、工具参数、程序路径或凭据地址。
record PanelFacts {
    io: Bool
    screen: Bool
    image: Bool
    review: Bool
    release: Bool
    start_player: Bool
    asks_draft: Bool
    pages: Bool
    receipt: Bool
    credential: Bool
    from_trial: Bool
    parallel: Bool
    leave: Bool
    opened: Bool
}

choice PanelStep {
    invoke_tool(unmount: Bool)
    release_handle
    ask_draft
    present_pages(promote: Bool)
    finish_page
    request_key
    paint
    open_image
    show_answer(approval: Bool)
    leave_window
}

fn panel_step(facts: PanelFacts) -> Result[PanelStep, String] {
    const conflict = "主控回执包含冲突操作，请重新打开。"
    if facts.leave {
        // 只有宿主刚确认新软件已经打开，才能关掉这个窗口。
        if not facts.opened or not facts.screen or facts.io or facts.image or facts.review or facts.asks_draft or facts.pages or facts.receipt or facts.credential {
            return err(conflict)
        }
        return ok(PanelStep.leave_window)
    }
    if facts.io {
        if facts.screen or facts.image or facts.review or (facts.release and facts.start_player) {
            return err(conflict)
        }
        if facts.release {
            return ok(PanelStep.release_handle)
        }
        return ok(PanelStep.invoke_tool(unmount: facts.start_player))
    }
    if facts.screen {
        // 方案对话可同时标记 review，只展示对话，不能据此批准本机操作。
        if facts.image {
            return err(conflict)
        }
        if facts.asks_draft {
            if facts.pages or facts.receipt or facts.credential {
                return err(conflict)
            }
            return ok(PanelStep.ask_draft)
        }
        if facts.pages {
            if facts.receipt or facts.credential {
                return err(conflict)
            }
            return ok(PanelStep.present_pages(promote: facts.from_trial and facts.parallel))
        }
        if facts.receipt {
            if facts.credential {
                return err(conflict)
            }
            return ok(PanelStep.finish_page)
        }
        if facts.credential {
            return ok(PanelStep.request_key)
        }
        return ok(PanelStep.paint)
    }
    if facts.image {
        if facts.review {
            return err(conflict)
        }
        return ok(PanelStep.open_image)
    }
    return ok(PanelStep.show_answer(approval: facts.review))
}

// 一次输入可能经过多次工具交付。终态一到，本次查询仍在途的进度全部过期。
choice TurnStep {
    skip_packet
    progress(show: Bool, delay_ms: I64)
    display_answer
    deliver_panel
    report_error(close: Bool)
    close_channel(reason: String)
}

fn turn_step(role: String, outcome: String, application: Bool) -> TurnStep {
    if role == "closed" {
        return TurnStep.close_channel(reason: "宿主已经停止。")
    }
    if role == "old" or role == "event" {
        return TurnStep.skip_packet
    }
    if role == "progress" and not application {
        return TurnStep.progress(show: outcome == "text", delay_ms: 350)
    }
    if role == "result" {
        if outcome == "error" {
            return TurnStep.report_error(close: not application)
        }
        if application and (outcome == "text" or outcome == "empty") {
            return TurnStep.display_answer
        }
        if not application and outcome == "panel" {
            return TurnStep.deliver_panel
        }
    }
    return TurnStep.close_channel(reason: "宿主回复与当前调用不符，已停止。")
}

// 文本应用每个窗口只有一个宿主。保留最后确认的镜像，不保存应用状态。
record ApplicationOpening {
    serial: I64
    image: String
    replacing: Bool
    limit_ms: I64
    phase: String
}

choice ApplicationResult {
    publish_image(image: String, warning: String, record_failure: String)
    keep_image(reason: String)
    close_instance(reason: String)
}

// 对应项目构建目录的正十进制 u64 编号。不要把 active.txt 当作任意路径。
fn application_image(image: String) -> Bool {
    const parts = image.split("/")
    if parts.len() != 2 or parts[1] != "work.App.xs" {
        return false
    }
    const serial = parts[0]
    return not serial.is_empty() and not serial.starts_with("0") and (
        serial.len() < 20
        or (serial.len() == 20 and serial <= "18446744073709551615")
    ) and serial.chars().all(|c| c >= '0' and c <= '9')
}

fn publish_image(image: String, warning: String) -> ApplicationResult {
    var failed = "应用已在运行，但未能记录启动版本。下次打开可能仍是旧版。"
    if not warning.is_empty() {
        set failed = "\{warning}\n\{failed}"
    }
    return ApplicationResult.publish_image(image: image, warning: warning, record_failure: failed)
}

// 界面只看分类与标题。票据、计时起点、提供方账本及实际对象留在受信宿主。
record ApprovalCategory {
    kind: String
    title: String
}

// 标题可以修改。主体、提供方、历史目录和提供方账本是已保存决定的身份，必须一起保持。
record ApprovalSource {
    category: ApprovalCategory
    principal: String
    provider: String
    history: String
    book: String
}

fn desktop_source(
    kind: String,
    title: String,
    key: String,
    provider: String,
) -> ApprovalSource {
    return ApprovalSource {
        category: ApprovalCategory { kind: kind, title: title },
        principal: "xstudio-\{key}",
        provider: provider,
        history: "\{key}-permissions",
        book: "\{key}.book",
    }
}

fn desktop_sources() -> List[ApprovalSource] {
    return [
        ApprovalSource {
            category: ApprovalCategory { kind: "names", title: "目录名称" },
            principal: "xstudio-local",
            provider: "local-directory-v1",
            history: "permissions",
            book: "directory.book",
        },
        desktop_source(kind: "read", title: "文件正文", key: "read", provider: "local-read-file-v1"),
        desktop_source(
            kind: "readTree",
            title: "目录内读取",
            key: "tree-read",
            provider: "local-tree-read-v1",
        ),
        desktop_source(
            kind: "writeTree",
            title: "目录内写入",
            key: "tree-write",
            provider: "local-tree-write-v1",
        ),
        desktop_source(
            kind: "create",
            title: "新建文件",
            key: "create",
            provider: "local-create-file-v1",
        ),
        desktop_source(kind: "write", title: "改写文件", key: "write", provider: "local-write-file-v1"),
        desktop_source(
            kind: "program",
            title: "前台程序",
            key: "program",
            provider: "local-program-v1",
        ),
        desktop_source(
            kind: "command",
            title: "前台命令",
            key: "command",
            provider: "local-command-v1",
        ),
        desktop_source(
            kind: "connector",
            title: "连接器工具",
            key: "connector",
            provider: "connector-tool-v1",
        ),
    ]
}

choice ApprovalStage {
    initial
    exact
    directory
    single
}

choice DesktopApproval {
    ordinary
    scoped(plan: String, tree: Bool)
}

// 目录读取和写入只能由单文件申请派生，不能直接请求目录权限。
fn approval_file(kind: String) -> Bool {
    return kind == "read" or kind == "create" or kind == "write"
}

// 只决定交给哪个接收者，主控仍需核对项目、模型和待确认事项。
// 发行版限制、目录身份、实际运行的进程和已收回的权限由宿主独立检查。
choice SessionAction {
    route_launch
    route_dialogue
    route_expired
    route_submit
    route_timers
    route_confirm
    route_clock
    route_jobs
    route_all_jobs
    route_review
    route_start
    route_overview
    route_resident
}

fn classify_session(
    head: String,
    bare: Bool,
    all_items: Bool,
    attached: Bool,
    started: Bool,
    dialogue: Bool,
) -> SessionAction {
    // 问答与已有主控绑定，不能为了接收旧回答而新开会话。
    if dialogue {
        if not started or attached or not bare or not head.is_empty() {
            return SessionAction.route_expired
        }
        return SessionAction.route_dialogue
    }
    if not started {
        if not attached and bare and (head == "/定时" or head == "/timers") {
            return SessionAction.route_timers
        }
        return SessionAction.route_launch
    }
    if not attached {
        if bare and head == desktop_commands().clock {
            return SessionAction.route_clock
        }
        if head == "/后台" {
            if bare {
                return SessionAction.route_jobs
            }
            if all_items {
                return SessionAction.route_all_jobs
            }
        }
    }
    if bare {
        if head == desktop_commands().confirm {
            return SessionAction.route_confirm
        }
        if head == "/常驻" {
            return SessionAction.route_review
        }
        if head == desktop_commands().resident {
            return SessionAction.route_start
        }
        if head == "/常驻任务" {
            return SessionAction.route_overview
        }
    }
    if ["/常驻", "/常驻任务", "/核实常驻", "/常驻输出", "/停止常驻", "/接续常驻"].contains(head) {
        return SessionAction.route_resident
    }
    return SessionAction.route_submit
}

// 窗口只识别本机边界。具体会话和任务动作从设置线直接传给主控，
// 不从浏览器消息或模型生成的 JSON 中取动作。
choice DesktopInput {
    launch
    timers
    turn(route: SessionAction, exits: Bool)
    supervise(route: SessionAction)
}

// 仅这些动作需要采样当前窗口的已退出进程，不读取标准输出。
fn needs_exits(route: SessionAction) -> Bool {
    return [
        SessionAction.route_clock,
        SessionAction.route_jobs,
        SessionAction.route_all_jobs,
    ].contains(route)
}

record ResidentOffer {
    plan: String
    owner: JobRecipient
    operation: Operation
}

choice SupervisorRequest {
    inspect(offer: ResidentOffer)
    start(offer: ResidentOffer)
    enumerate(owner: JobRecipient)
    sample(owner: JobRecipient)
}
