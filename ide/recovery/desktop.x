use std.hash
use std.json
use std.text

// 只在桌面受信调用之间传递。摘要用于发现两次装配的差异，不能充当用户许可。
record ResidentHandoff {
    fingerprint: Bytes
    message: String
}

record DesktopOrder {
    plan: JobPlan
    encoded: String
    fingerprint: Bytes
}

// 发起方与独立监督者各自从确认过的命令和本机环境构造，不接受页面拼好的参数。
// PowerShell 5.1 会把规范路径中的问号当通配符。从进程取实际目录，不拼入路径文本。
fn desktop_order(
    task: String,
    command: String,
    system_root: String,
) -> Result[DesktopOrder, String] {
    if task.len() != 17 or not task.starts_with("task-") or not text.slice(
        s: task,
        start: 5,
        end: task.len(),
    ).chars().all(
        |c| (c >= 'a' and c <= 'z') or (c >= 'A' and c <= 'Z') or (c >= '0' and c <= '9'),
    ) {
        return err("无效任务号。")
    }
    if command.trim().is_empty() or command.len() > 32000 or system_root.is_empty() {
        return err("常驻命令或系统目录无效。")
    }
    const init =
        \\[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
        \\& { $d=[Environment]::CurrentDirectory
        \\if ($d.StartsWith('\\?\UNC\')) { $d='\\'+$d.Substring(8) }
        \\elseif ($d.StartsWith('\\?\')) { $d=$d.Substring(4) }
        \\Set-Location -LiteralPath $d -ErrorAction Stop }
        \\if (-not $?) { exit 1 }
    const plan = JobPlan {
        version: 2,
        task: task,
        operation: task,
        args: [
            system_root,
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "\{init}\n\{command}",
        ],
        directory_key: some("work"),
        timeout_ms: 3600000,
    }
    const encoded = json.encode(plan)
    const bytes = encoded.bytes()
    if bytes.len() > 65536 {
        return err("常驻任务记录超过 64 KiB，请缩短命令。")
    }
    if not plan.intent(true).is_ok() {
        return err("常驻命令或系统目录无效。")
    }
    return ok(DesktopOrder { plan: plan, encoded: encoded, fingerprint: hash.sha256(bytes) })
}
