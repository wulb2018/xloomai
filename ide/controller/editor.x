use std.fs
use std.json
use std.os
use std.system

/// 可信设置窗口拿到的副本。损坏时没有可编辑配置。
pub record Draft {
    revision: I64
    state: Load
    current: Option[Settings]
}

/// 备份和发布失败分别处理，换名后核对失败时保留原始同步证据。
pub choice SaveError {
    read(cause: Problem)
    invalid
    stale
    host(cause: system.SystemErr)
    short_write(count: I64)
    backup_mismatch
    published_unverified(evidence: os.Publication)
    publish_failed(cause: os.PublishFailure)
}

/// 只有回读内容相同才返回此结果。调用方还须检查同步证据。
pub record Saved {
    evidence: os.Publication
    backup: Option[String]
    warning: Option[system.SystemErr]
}

fn target(name: String, windows: Bool) -> os.Relative {
    if windows {
        return os.Relative { names: [os.wide(name)] }
    }
    return os.Relative { names: [os.OsString.linux(name.bytes())] }
}

/// 仅向可信的设置编辑器开放。只读和写入键须绑定到同一用户的同一私有目录。
strand Editor @1 {
    need home: fs.Folder@1
    need files: os.Files@1
    keep revision: I64 = 0
    var opened: Bool = false
    var damaged: Bool = false
    var original: Option[Bytes] = none

    fn read() -> Result[Option[Bytes], Problem] {
        if home.can_write() {
            return err(Problem.writable)
        }
        const raw = home.read(path: "settings.json", start: 0, len: 1048577) else |why| {
            match why {
                missing(_) => {
                    return ok(none)
                }
                _ => {
                    return err(Problem.storage(why))
                }
            }
        }
        if raw.len() > 1048576 {
            return err(Problem.large)
        }
        return ok(some(raw))
    }

    /// 刷新编辑副本，作废旧页面。未创建和损坏分开处理。
    tool edit() -> Result[Draft, Problem] {
        hold {
            set opened = false
            set original = none
            if revision == 9223372036854775807 {
                return err(Problem.exhausted)
            }
            set revision = revision + 1
            const raw = read()?
            set original = copy(raw)
            set opened = true
            set damaged = false
            const bytes = raw else {
                return ok(Draft { revision: revision, state: Load.fresh, current: some(blank()) })
            }
            const config = decode(bytes) else {
                set damaged = true
                return ok(Draft { revision: revision, state: Load.damaged, current: none })
            }
            return ok(Draft { revision: revision, state: Load.loaded, current: some(config) })
        }
    }

    /// 保存经厂商策略校验的非秘密配置，不能用它覆盖损坏文件。
    tool save(
        expected: I64,
        windows: Bool,
        settings: Settings,
    ) -> Result[Saved, SaveError] uses fire {
        hold {
            if not opened or revision != expected or damaged {
                return err(SaveError.stale)
            }
            const data = json.encode(settings).bytes()
            if data.len() > 1048576 or decode(data) != some(settings) {
                return err(SaveError.invalid)
            }
            const answer = fire transaction(windows: windows, data: data, backup: none)
                compensate none
            return answer
        }
    }

    /// 用户确认后备份损坏文件并重建。编号由可信主控给出，已存在的备份不会被覆盖。
    tool rebuild(
        expected: I64,
        windows: Bool,
        number: I64 in 1..=9223372036854775807,
    ) -> Result[Saved, SaveError] uses fire {
        hold {
            if not opened or revision != expected or not damaged or original.is_none() {
                return err(SaveError.stale)
            }
            const name = "settings-\{number}.bak"
            const answer = fire transaction(
                windows: windows,
                data: json.encode(blank()).bytes(),
                backup: some(name),
            )
                compensate none
            return answer
        }
    }

    /// 仅供持有 settings.lock 的受信配置桥。调用期间由桥保持同一把锁，不再次加锁。
    /// 每个发布计划使用独立的新实例，核实原件并重新计算完整变更后才能落盘。
    /// number: 损坏原件的备份编号，已存在时拒绝覆盖
    tool publish_locked(
        plan: PublicationPlan,
        windows: Bool,
        number: I64 in 1..=9223372036854775807,
    ) -> Result[Saved, SaveError] uses fire {
        hold {
            if revision != 0 or opened {
                return err(SaveError.stale)
            }
            set revision = 1
            const raw = read() else |reason| {
                return err(SaveError.read(reason))
            }
            if source_digest(raw) != plan.source {
                return err(SaveError.stale)
            }
            const next = prepare_change(raw: raw, change: plan.change) else {
                return err(SaveError.invalid)
            }
            if next != plan.proposed {
                return err(SaveError.stale)
            }
            set original = copy(raw)
            var backup: Option[String] = none
            if next.backup {
                set backup = some("settings-\{number}.bak")
            }
            const result = fire replace(
                windows: windows,
                data: next.content.bytes(),
                backup: backup,
            )
                compensate none
            const response = result else |why| {
                return err(SaveError.host(why))
            }
            return response
        }
    }

    fn transaction(
        windows: Bool,
        data: Bytes,
        backup: Option[String],
    ) -> Result[Saved, SaveError] uses fire {
        set opened = false
        const attempt = fire lock_and_write(windows: windows, data: data, backup: backup)
            compensate none
        const saved = attempt else |why| {
            return err(SaveError.host(why))
        }
        return saved
    }

    fn lock_and_write(
        windows: Bool,
        data: Bytes,
        backup: Option[String],
    ) -> Result[Result[Saved, SaveError], system.SystemErr] uses fire {
        const options = os.OpenOptions {
            target: os.FileTarget.child(target(name: "settings.lock", windows: windows)),
            creation: os.Creation.open_or_create,
            access: os.Access.update,
            sparse: false,
        }
        resource guard = fire files.open(options)?
            compensate none
        const locked = fire files.try_lock(id: guard, mode: os.FileLock.exclusive)
            compensate none
        match locked {
            err(reason) => {
                files.close(guard)
                return err(reason)
            }
            ok(_) => {}
        }
        const result = fire replace(windows: windows, data: data, backup: backup)
            compensate none
        files.close(guard)
        return result
    }

    fn unchanged() -> Result[Bool, SaveError] {
        const now = read() else |why| {
            return err(SaveError.read(why))
        }
        if now != original {
            return err(SaveError.stale)
        }
        return ok(true)
    }

    fn replace(
        windows: Bool,
        data: Bytes,
        backup: Option[String],
    ) -> Result[Result[Saved, SaveError], system.SystemErr] uses fire {
        match unchanged() {
            err(reason) => {
                return ok(err(reason))
            }
            ok(_) => {}
        }
        match backup {
            some(name) => {
                const raw = original else {
                    return ok(err(SaveError.stale))
                }
                const saved = fire preserve(windows: windows, name: name, data: raw)?
                    compensate none
                if saved != raw.len() {
                    return ok(err(SaveError.short_write(saved)))
                }
                const copy_bytes = home.read(path: name, start: 0, len: 1048577) else |why| {
                    return ok(err(SaveError.read(Problem.storage(why))))
                }
                if raw != copy_bytes {
                    return ok(err(SaveError.backup_mismatch))
                }
            }
            none => {}
        }
        const options = os.OpenOptions {
            target: os.FileTarget.temporary(os.Relative { names: [] }),
            creation: os.Creation.exclusive,
            access: os.Access.update,
            sparse: false,
        }
        resource file = fire files.open(options)?
            compensate none
        const sent = fire files.write(id: file, data: data)
            compensate none
        const n = sent else |why| {
            files.close(file)
            return err(why)
        }
        if n != data.len() {
            files.close(file)
            return ok(err(SaveError.short_write(n)))
        }
        match unchanged() {
            err(reason) => {
                files.close(file)
                return ok(err(reason))
            }
            ok(_) => {}
        }
        const request = os.Replacement {
            destination: target(name: "settings.json", windows: windows),
            backup: none,
            durable: true,
        }
        const published = fire files.publish(id: file, request: request)
            compensate none
        files.close(file)
        const saved = publication(result: published, backup: backup) else |e| {
            return ok(err(e))
        }
        const evidence = saved.evidence
        const checked = read() else {
            return ok(err(SaveError.published_unverified(evidence)))
        }
        if checked != some(data) {
            return ok(err(SaveError.published_unverified(evidence)))
        }
        return ok(ok(saved))
    }

    fn preserve(
        windows: Bool,
        name: String,
        data: Bytes,
    ) -> Result[I64, system.SystemErr] uses fire {
        const options = os.OpenOptions {
            target: os.FileTarget.child(target(name: name, windows: windows)),
            creation: os.Creation.exclusive,
            access: os.Access.update,
            sparse: false,
        }
        resource file = fire files.open(options)?
            compensate none
        const sent = fire files.write(id: file, data: data)
            compensate none
        const n = sent else |why| {
            files.close(file)
            return err(why)
        }
        const synced = fire files.sync(id: file, level: os.Sync.full)
            compensate none
        files.close(file)
        synced?
        return ok(n)
    }
}

fn publication(
    result: Result[os.Publication, os.PublishFailure],
    backup: Option[String],
) -> Result[Saved, SaveError] {
    match result {
        ok(report) => {
            return ok(Saved { evidence: report, backup: backup, warning: none })
        }
        err(why) => {
            const info = why.evidence
            if info.visible != some(true) or not info.file_synced or info.directory_synced {
                return err(SaveError.publish_failed(why))
            }
            return ok(Saved { evidence: info, backup: backup, warning: some(why.cause) })
        }
    }
}
