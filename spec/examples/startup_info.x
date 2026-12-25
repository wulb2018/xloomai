use std.os
use std.system

/// 从授权的启动快照取得工作目录的显示文字。
strand Startup @1 {
    need env: os.Environment@1

    /// 不索取任何环境变量。
    tool location() -> Result[String, system.SystemErr] {
        const snap = env.snapshot([])
        const info = snap?
        return ok(info.cwd.display())
    }
}
