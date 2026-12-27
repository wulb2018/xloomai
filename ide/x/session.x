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
