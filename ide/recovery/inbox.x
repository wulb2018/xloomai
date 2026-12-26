use std.fs
use std.jobs
use std.json
use std.system
use std.text

/// 由可信业务接收端在同一次提交中持久保存。任务登记来自监督者。
pub record Checkpoint {
    version: I64
    progress: jobs.Progress
}

/// 只有持久接收过终态的任务才可发送最终确认。
pub choice Delivery {
    waiting
    incoming(event: jobs.Update)
    confirm
    done
    review
}

/// 日志错误、已撤权和身份冲突不能转为重启。
pub choice InboxError {
    storage(cause: fs.FsErr)
    host(cause: system.SystemErr)
    invalid
    changed
}

/// 一条可信的 IDE 后台任务接收通道。只读固定回执，不从工具参数接收身份。
strand Inbox @1 {
    need receipts: fs.Folder@1
    need supervisor: jobs.Supervisor@1

    fn checkpoint() -> Result[jobs.Progress, InboxError] {
        if receipts.can_write() {
            return err(InboxError.invalid)
        }
        const raw = receipts.read(path: "checkpoint.json", start: 0, len: 65537) else |why| {
            return err(InboxError.storage(why))
        }
        if raw.len() > 65536 {
            return err(InboxError.invalid)
        }
        const source = text.decode(raw) else {
            return err(InboxError.invalid)
        }
        const saved = json.decode_strict[Checkpoint](source) else {
            return err(InboxError.invalid)
        }
        const p = saved.progress
        const k = p.lease
        if saved.version != 1 or k.caller.is_empty() or k.supervisor.is_empty() or k.generation <= 0 or k.task.trim().is_empty() or k.operation.trim().is_empty() or p.sequence < 0 {
            return err(InboxError.invalid)
        }
        if p.acknowledged {
            match p.phase {
                completed(_) => {}
                _ => {
                    return err(InboxError.invalid)
                }
            }
        }
        if (p.sequence == 0) != (p.phase == jobs.Phase.reserved) {
            return err(InboxError.invalid)
        }
        return ok(p)
    }

    fn verify(p: jobs.Progress) -> Result[jobs.Progress, InboxError] {
        const live = supervisor.inspect(p.lease) else |why| {
            return err(InboxError.host(why))
        }
        if live.lease != p.lease or live.sequence < p.sequence {
            return err(InboxError.changed)
        }
        if live.sequence == p.sequence {
            if live.phase != p.phase or (p.acknowledged and not live.acknowledged) {
                return err(InboxError.changed)
            }
        } else {
            if live.acknowledged or p.acknowledged or p.phase == jobs.Phase.uncertain {
                return err(InboxError.changed)
            }
            if p.sequence > 0 {
                const previous = supervisor.next(
                    lease: p.lease,
                    sequence: p.sequence - 1,
                    timeout_ms: 0,
                ) else |why| {
                    return err(InboxError.host(why))
                }
                const event = previous else {
                    return err(InboxError.changed)
                }
                if event.lease != p.lease or event.sequence != p.sequence or event.phase != p.phase {
                    return err(InboxError.changed)
                }
            }
        }
        return ok(live)
    }

    /// 返回下一条连续事件。未持久接收时重复交付同一条，不自行推进。
    tool poll(timeout_ms: I64 in 0..=1000) -> Result[Delivery, InboxError] {
        const saved = checkpoint()?
        const live = verify(saved)?
        if checkpoint()? != saved {
            return err(InboxError.changed)
        }
        match saved.phase {
            completed(_) => {
                if live.sequence != saved.sequence {
                    return err(InboxError.changed)
                }
                if live.acknowledged {
                    return ok(Delivery.done)
                }
                return ok(Delivery.confirm)
            }
            uncertain => {
                return ok(Delivery.review)
            }
            _ => {}
        }
        if saved.acknowledged or live.acknowledged {
            return err(InboxError.changed)
        }
        const incoming = supervisor.next(
            lease: saved.lease,
            sequence: saved.sequence,
            timeout_ms: timeout_ms,
        ) else |why| {
            return err(InboxError.host(why))
        }
        if checkpoint()? != saved {
            return err(InboxError.changed)
        }
        const event = incoming else {
            if live.sequence > saved.sequence {
                return err(InboxError.changed)
            }
            return ok(Delivery.waiting)
        }
        var copy_of_cursor = saved
        if not copy_of_cursor.accept(event) {
            return err(InboxError.changed)
        }
        return ok(Delivery.incoming(event))
    }

    /// 再读已提交的终态，核对监督者的原始日志。确认丢失时可重复查询。
    tool confirm() -> Result[Bool, InboxError] uses fire {
        const saved = checkpoint()?
        match saved.phase {
            completed(_) => {}
            _ => {
                return ok(false)
            }
        }
        const live = verify(saved)?
        if live.sequence != saved.sequence or checkpoint()? != saved {
            return err(InboxError.changed)
        }
        if not live.acknowledged {
            const ack = fire supervisor.acknowledge(lease: saved.lease, sequence: saved.sequence)
                compensate none
            match ack {
                err(why) => {
                    return err(InboxError.host(why))
                }
                ok(_) => {}
            }
        }
        return ok(true)
    }
}
