use std.admin
use std.system

/// 只读资源查看器。服务和资源范围由启动者限定。
strand Monitor @1 {
    need reader: admin.Inspector@1

    /// 读取当前服务账户、进程数、内存用量及有效配额。
    tool snapshot() -> Result[Option[admin.Sample], system.SystemErr] {
        const current = reader.sample()?
        if not current.valid() {
            return ok(none)
        }
        return ok(some(current))
    }

    /// 从上次成功的游标继续，遇到缺口或换代时不推进。
    /// cursor: 调用者保存的游标，首次从零开始
    tool recent(cursor: admin.Cursor) -> Result[Option[List[admin.Event]], system.SystemErr] {
        const current = reader.sample()?
        if not current.valid() or cursor.target != current.target or cursor.through < 0 {
            return ok(none)
        }
        const rows = reader.events(cursor: cursor, limit: 128)?
        var next = cursor
        if not next.accept(target: rows.target, events: rows.events) {
            return ok(none)
        }
        return ok(some(rows.events))
    }
}

/// 仅供另行获准的维护者加载，和只读查看器分开。
strand Maintainer @1 {
    need reader: admin.Inspector@1
    need writer: admin.Maintenance@1

    /// 核对撤销历史，提交一次并回读。结果不符时先核实，不能自动重试。
    /// request: 已向操作人展示的完整请求
    tool change(request: admin.Change) -> Result[Bool, system.SystemErr] uses fire {
        if not request.valid() or reader.read()? != request.before {
            return ok(false)
        }
        match request.undo_of {
            some(id) => {
                const original = writer.receipt(id)? else {
                    return ok(false)
                }
                if original.reversal(
                    current: request.before,
                    operation: request.operation,
                ) != some(request) {
                    return ok(false)
                }
            }
            none => {}
        }
        fire writer.commit(request)?
            compensate none
        return ok(
            writer.receipt(
                request.operation,
            )? == some(request) and request.verified(reader.read()?),
        )
    }
}
