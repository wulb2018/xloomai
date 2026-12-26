use std.fs
use std.jobs
use std.json
use std.os
use std.system
use std.text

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

/// 独占短任务的回执目录。只在受信的 IDE 主控中绑定，不提供给模型。
strand Archive @1 {
    need receipts: fs.Folder@1
    need files: os.Files@1
    need supervisor: jobs.Supervisor@1

    // 每根线绑定一次登记。切换任务必须显式更换实例。
    keep pinned: Option[jobs.Lease] = none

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
            const saved = read_saved()?
            verify(saved)?
            if read_saved()? != saved {
                return err(ArchiveError.changed)
            }
            return ok(saved)
        }
    }

    /// 每次至多吸收一个事件，平台参数只决定固定文件名的编码。
    tool advance(windows: Bool) -> Result[Transfer, ArchiveError] uses fire {
        hold {
            const report = fire ingest(windows)
                compensate none
            return report
        }
    }

    fn ingest(windows: Bool) -> Result[Transfer, ArchiveError] uses fire {
        const saved = read_saved()?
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
            timeout_ms: 0,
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
