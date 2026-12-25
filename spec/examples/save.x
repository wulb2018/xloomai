use std.os
use std.system

/// 报告停止在哪一步，发布失败保留目标可见性和同步证据。
pub choice SaveError {
    invalid_name
    open_failed(cause: system.SystemErr)
    write_failed(cause: system.SystemErr)
    short_write(completed: I64)
    publish_failed(cause: os.PublishFailure)
}

/// 在放行根目录中准备临时文件，再替换同层目标。
strand Save @1 {
    need files: os.Files@1

    /// 临时文件只写一次。短写时放弃，不发布残缺内容。
    /// name: 一个原始文件名
    /// data: 要保存的完整字节
    tool save(name: os.OsString, data: Bytes) -> Result[os.Publication, SaveError] uses fire {
        const target = os.Relative { names: [name] }
        if not target.valid(true) and not target.valid(false) {
            return err(SaveError.invalid_name)
        }
        const options = os.OpenOptions {
            target: os.FileTarget.temporary(os.Relative { names: [] }),
            creation: os.Creation.exclusive,
            access: os.Access.update,
            sparse: false,
        }
        const result = fire stage(options: options, target: target, data: data)
            compensate none
        const attempted = result else |e| {
            return err(SaveError.open_failed(e))
        }
        return attempted
    }

    fn stage(
        options: os.OpenOptions,
        target: os.Relative,
        data: Bytes,
    ) -> Result[Result[os.Publication, SaveError], system.SystemErr] uses fire {
        resource f = fire files.open(options)?
            compensate none
        const result = fire files.write(id: f, data: data)
            compensate none
        const count = result else |e| {
            files.close(f)
            return ok(err(SaveError.write_failed(e)))
        }
        if count != data.len() {
            files.close(f)
            return ok(err(SaveError.short_write(count)))
        }
        const request = os.Replacement { destination: target, backup: none, durable: true }
        const published = fire files.publish(id: f, request: request)
            compensate none
        files.close(f)
        return ok(match published {
            ok(report) => ok(report)
            err(e) => err(SaveError.publish_failed(e))
        })
    }
}
