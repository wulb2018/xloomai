use std.fs
use std.json
use std.net
use std.project
use std.text

/// 窗口只渲染消息。用户要求运行时，另一个无授权宿主打开镜像。
pub record Panel {
    /// 给用户的文字。
    message: String
    /// 要打开的本地应用镜像，空串表示留在 IDE。
    image: String
    /// 仅在有可提交的草稿时展示确认、取消按钮。
    review: Bool
}

fn say(message: String) -> Panel {
    return Panel { message: message, image: "", review: false }
}

fn help() -> String {
    return "直接说需求即可开发。首次使用可输入 /示例 制作随手记。\n/运行 打开应用  ·  /源码 查看文件\n/编译 检查、测试和构建  ·  /撤回 恢复上次修改\n/预览 需求  先看通过检查的代码，再选 /确认 或 /取消。\n/写入 后接完整 X 源码，保留原测试。\n/设置 选择模型  ·  /用量 查看请求次数\n联网开发会发送需求、此项目的源码、测试和诊断。"
}

/// 在临时项目里检查改动，成功后整批写回。
strand Studio @1 {
    need app: project.Project@1
    need scratch: project.Project@1
    need guide: fs.Folder@1
    need images: fs.Folder@1
    need http: net.Http@1

    var busy: Bool = false
    var phase: String = ""
    var requests: I64 = 0
    var pending: Option[List[project.Change]] = none

    /// 读取当前步骤，等待网络或编译时仍可调用。
    tool status() -> String {
        return phase
    }

    /// 提交一句要求，或执行本地命令。
    /// input: 用户原文
    /// provider: 宿主已授权的服务
    /// model: 选定的模型名
    tool submit(input: String, provider: String, model: String) -> Panel uses fire {
        var url = ""
        for service in services() {
            if service.id == provider {
                set url = service.url
            }
        }
        const link = Connection {
            id: provider,
            url: url,
            anthropic: provider == "anthropic",
            keyed: provider != "ollama",
            effort: "",
        }
        const panel = fire dispatch(input: input, link: link, model: model)
            compensate none
        return panel
    }

    /// 在宿主批准的模型接口上工作。
    /// input: 用户输入
    /// link: 宿主选择的接口
    /// model: 模型名
    tool submit_to(input: String, link: Connection, model: String) -> Panel uses fire {
        const panel = fire dispatch(input: input, link: link, model: model)
            compensate none
        return panel
    }

    fn dispatch(input: String, link: Connection, model: String) -> Panel uses fire {
        if busy {
            return say("上一项工作还没完成。")
        }
        set busy = true
        set phase = copy("正在读取项目")
        const result = fire handle(input: input.trim(), link: link, model: model)
            compensate none
        set busy = false
        set phase = copy("")
        return match result {
            ok(panel) => panel
            err(why) => say("项目操作没有完成。\n\{why}")
        }
    }

    fn handle(
        input: String,
        link: Connection,
        model: String,
    ) -> Result[Panel, project.ProjectErr] uses fire {
        if input.is_empty() or input == "/帮助" or input == "/" {
            return ok(say(help()))
        }
        if input == "/用量" {
            return ok(say("本次会话共发起 \{requests} 次模型请求。"))
        }
        if input == "/取消" {
            set pending = none
            return ok(say("已丢弃预览。"))
        }
        if input == "/确认" {
            const proposal = pending else {
                return ok(say("没有待确认的预览。"))
            }
            // 先取走再让出执行权。沿用预览开始前读到的 rev，文件变过就拒绝。
            const changes = copy(proposal)
            set pending = none
            fire app.write(changes)?
                compensate none
            return ok(say("已保存预览中的源码和测试。输入 /运行 打开应用。"))
        }
        if input == "/模型" {
            if model.is_empty() {
                return ok(say("离线模式。输入 /设置 选择厂商和模型。"))
            }
            return ok(say("\{link.id} · \{model}\n模型请求会带上当前项目的源码、测试和诊断。"))
        }
        if app.list()?.is_empty() {
            fire app.write(empty_project())?
                compensate none
        }
        if app.read("x.pack")?.text != manifest() {
            return ok(say("包清单不是X 项目的固定清单，已停止。"))
        }
        const original = Snapshot {
            main: app.read("main.x")?,
            checks: app.read("main_test.x")?,
            history: app.read("history.json")?,
        }
        const current = original.code()
        if input == "/源码" {
            return ok(say("main.x\n\{current.source}\nmain_test.x\n\{current.tests}"))
        }
        if input == "/撤回" {
            const changes = original.restore() else |why| {
                return ok(say(why))
            }
            fire app.write(changes)?
                compensate none
            return ok(say("已恢复上一个版本的源码和测试。输入 /运行 打开它。"))
        }
        var next = current
        const build_only = input == "/编译" or input == "/运行"
        const preview = input.starts_with("/预览 ")
        const generate = preview or not input.starts_with("/")
        var goal = input
        if preview {
            set goal = text.slice(s: input, start: 4, end: input.len()).trim()
        }
        if input == "/示例" {
            set next = example()
        } else if input.starts_with("/写入 ") or input.starts_with("/写入\n") or input.starts_with(
            "/写入\r\n",
        ) {
            set next.source = "\{text.slice(s: input, start: 4, end: input.len()).trim()}\n"
        } else if build_only {
            if current.source.is_empty() {
                return ok(say("项目是空的。输入 /示例 或者说说你想做什么。"))
            }
        } else if not generate {
            return ok(say(help()))
        }
        if not build_only {
            set pending = none
        }
        var manual = ""
        if generate {
            if model.is_empty() {
                return ok(say("离线模式。输入 /示例 试用，或输入 /模型 查看如何选择模型。"))
            }
            const book = guide.read_text("SKILL.md") else |why| {
                return ok(say("无法读取 X 语言手册。\n\{why}"))
            }
            set manual = book
        }
        if scratch.list()?.is_empty() {
            fire scratch.write(empty_project())?
                compensate none
        }
        if scratch.read("x.pack")?.text != manifest() {
            return ok(say("试编译目录里的清单被改动，已停止。"))
        }
        var feedback = ""
        for turn in 1..=3 {
            if generate {
                set phase = copy("第 \{turn} 轮 · 正在生成 X 代码")
                const task = Task { request: goal, current: next, diagnostics: feedback }
                const req = question(
                    link: link,
                    model: model,
                    manual: manual,
                    task: task,
                ) else |why| {
                    return ok(say(why))
                }
                set requests = requests + 1
                const sent = fire http.send(req)
                    compensate none
                const response = sent else |why| {
                    return ok(say("连接模型失败。\n\{why}"))
                }
                const proposed = answer(anthropic: link.anthropic, response: response) else |why| {
                    return ok(say(why))
                }
                set next = proposed
            }
            if next.source.len() + next.tests.len() > 65536 {
                return ok(say("本版支持最多 64 KiB 的源码和测试，项目没有改变。"))
            }
            set next.source = text.replace(s: next.source, old: "\r\n", new: "\n")
            set next.tests = text.replace(s: next.tests, old: "\r\n", new: "\n")
            set phase = copy("正在检查代码并运行测试")
            const files = [
                project.Change.edit(
                    path: "main.x",
                    old: scratch.read("main.x")?,
                    text: next.source,
                ),
                project.Change.edit(
                    path: "main_test.x",
                    old: scratch.read("main_test.x")?,
                    text: next.tests,
                ),
            ]
            fire scratch.write(files)?
                compensate none
            const tested = scratch.run_tests()?
            set feedback = diagnostic(tested)
            if tested.is_ok() and generate and tested.passed == 0 {
                set feedback = "必须提供至少一个能运行的 test 块。"
            }
            if feedback.is_empty() and tested.is_ok() {
                set phase = copy("正在编译应用")
                const built = scratch.build()?
                const image = built.image("work.App") else {
                    set feedback = "请提供一根名为 App 的线。\n\{built.problems}"
                    if not generate {
                        break
                    }
                    continue
                }
                const directory = image.split("/")[0]
                const schema = images.read_text("\{directory}/work.App.tools.json") else {
                    set feedback = "App 没有工具说明。请加上有文档注释的 tool reply(input: String) -> String。"
                    if not generate {
                        break
                    }
                    continue
                }
                if not accepts_input(schema) or built.images.len() != 1 {
                    set feedback = "只支持一根线 App，必须有普通工具 tool reply(input: String) -> String。"
                    if not generate {
                        break
                    }
                    continue
                }
                var summary = "编译成功 · 通过 \{tested.passed} 项测试"
                if tested.passed == 0 {
                    set summary = "编译成功 · 项目中暂无测试"
                }
                if next != current {
                    const previous = json.encode(History { before: current, written: next })
                    const changes = original.changes(next: next, history: previous)
                    if preview {
                        set pending = copy(some(changes))
                        return ok(Panel {
                            message: "\{summary} · 尚未写入\n/确认 保存，/取消 丢弃\n\nmain.x\n\{next.source}\nmain_test.x\n\{next.tests}",
                            image: "",
                            review: true,
                        })
                    }
                    fire app.write(changes)?
                        compensate none
                }
                if input == "/运行" {
                    return ok(Panel { message: summary, image: image, review: false })
                }
                return ok(say("\{summary}\n输入 /运行 打开应用，或输入 /源码 查看代码。"))
            }
            set feedback = text.slice(s: feedback, start: 0, end: 4000)
            if not generate {
                break
            }
        }
        return ok(say("没有通过，已保留原项目。\n\{feedback}"))
    }
}
