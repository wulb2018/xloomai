use std.os
use std.system

/// 在同一次观察中取得基线和后续变化。不会写入受观察的目录。
pub choice Observation {
    quiet
    stopped
    conflict
    invalid(why: os.ScanError)
    difference(delta: os.Delta)
}

/// 有界地等待一批变化，事件只触发重新枚举。
strand Monitor @1 {
    need feed: os.Changes@1

    /// 首次最多等一秒，之后等待最多半秒合并变化。
    tool observe() -> Result[Observation, system.SystemErr] {
        resource w = feed.open(path: os.Relative { names: [] }, capacity: 256)?
        const base = feed.snapshot(w)?
        if not base.complete {
            feed.close(w)
            return ok(Observation.invalid(os.ScanError.incomplete))
        }
        var p = os.Pending { sequence: base.sequence, first_ms: none, last_ms: none }
        var minimum = base.sequence
        var delay = 1000
        var remaining = 256
        while remaining > 0 {
            set remaining = remaining - 1
            const hint = feed.next(id: w, timeout_ms: delay)?
            match hint {
                cancelled => {
                    feed.close(w)
                    return ok(Observation.stopped)
                }
                invalidated => {
                    feed.close(w)
                    return ok(Observation.conflict)
                }
                changed(n, _) => {
                    if n > minimum {
                        set minimum = n
                    }
                }
                _ => {}
            }
            const tick = feed.now_ms(w)?
            const decision = p.decide(hint: hint, now_ms: tick)
            match decision {
                delay(until, next) => {
                    set p = next
                    set delay = until - tick
                }
                rescan => {
                    break
                }
                conflict => {
                    feed.close(w)
                    return ok(Observation.conflict)
                }
                stopped => {
                    feed.close(w)
                    return ok(Observation.stopped)
                }
                idle => {
                    feed.close(w)
                    return ok(Observation.quiet)
                }
            }
        }
        const fresh = feed.snapshot(w)?
        feed.close(w)
        if base.epoch != fresh.epoch or fresh.sequence < minimum {
            return ok(Observation.invalid(os.ScanError.stale))
        }
        return ok(match base.compare(fresh) {
            ok(delta) => Observation.difference(delta)
            err(why) => Observation.invalid(why)
        })
    }
}
