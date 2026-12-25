// 只运行用户指定的版本查询程序，不把输出内容交给调用方。
use std.process
use std.system

/// 查询受信程序的版本命令能否正常运行。
strand Version @1 {
    need app: system.Program@1

    /// 执行一次 --version，报告退出状态或调用失败的原因。
    tool status() -> Result[system.ExitStatus, system.ProcessFailure] uses fire {
        const result = fire app.run(process.Call.of(["--version"]))
            compensate none
        const output = result?
        return ok(output.status)
    }
}
