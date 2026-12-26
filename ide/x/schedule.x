use std.jobs
use std.time
use std.date
use std.text
use std.json

record Reminder {
    id: I64
    task: String
    due: I64
    period: I64
    daily: String
    provider: String
    model: String
}

fn next_day(clock: String) -> Result[I64, String] {
    const pair = clock.split(":")
    if pair.len() != 2 {
        return err("时间应为 HH:MM。")
    }
    const hour = text.parse_int(pair[0]).unwrap_or(-1)
    const minute = text.parse_int(pair[1]).unwrap_or(-1)
    const today = date.now(date.Zone.local)
    const initial = today.at(hour: hour, minute: minute, second: 0) else {
        return err("无效的时间。")
    }
    var at = initial
    if not today.is_before(at) {
        set at = at.add_days(1)
    }
    const instant = at.to_instant(date.Zone.local) else {
        return err("这个时间在本地不存在。")
    }
    return ok(time.unix_ms(instant))
}

fn reminder(args: json.Value, provider: String, model: String) -> Result[Reminder, String] {
    const task = field(v: args, key: "task").trim()
    const once = number(v: args, key: "after_minutes")
    const period = number(v: args, key: "every_minutes")
    const daily = field(v: args, key: "daily_at")
    if task.is_empty() or once < 0 or period < 0 or once > 5256000 or period > 5256000 or (
        once > 0
        and period > 0
    ) or ((once + period > 0) == not daily.is_empty()) {
        return err("需要任务内容，另选一种时间，分钟数必须是正数。")
    }
    const now = time.unix_ms(time.now())
    var due = now + ((once + period) * 60000)
    if not daily.is_empty() {
        set due = next_day(daily)?
    }
    return ok(
        Reminder {
            id: now,
            task: task,
            due: due,
            period: period,
            daily: daily,
            provider: provider,
            model: model,
        },
    )
}

record TimerBook {
    format: I64
    items: List[Reminder]
    running: Option[Reminder]
}

fn timer_book(raw: String) -> Result[TimerBook, String] {
    var book = TimerBook { format: 2, items: [], running: none }
    if raw.trim().starts_with("[") {
        const old = json.decode[List[Reminder]](raw) else {
            return err("旧定时任务文件无法读取。")
        }
        set book.items = old
    } else {
        const saved = json.decode[TimerBook](raw) else {
            return err("定时任务文件无法读取。")
        }
        if saved.format != 2 {
            return err("不支持的定时任务文件版本。")
        }
        set book = saved
    }
    var ids: Map[I64, Bool] = Map.new()
    for job in book.items {
        if job.id <= 0 or ids.contains(
            job.id,
        ) or job.due < 0 or job.period < 0 or job.period > 5256000 or (
            job.period > 0
            and not job.daily.is_empty()
        ) or job.task.trim().is_empty() {
            return err("定时任务编号重复或内容无效。")
        }
        ids.insert(key: job.id, value: true)
    }
    return ok(book)
}

fn timer_summary(book: TimerBook) -> String {
    const list = json.pretty(book.items)
    const job = book.running else {
        return list
    }
    return "以下任务未确认完成，可能已经产生外部操作，自动调度已暂停。请先核实结果，输入 /定时已核对 \{job.id} \{job.due} 只清除本次标记，不会补发。\n\{json.pretty(job)}\n后续任务\n\{list}"
}

fn claim_timer(
    book: TimerBook,
    provider: String,
    model: String,
    now: I64,
) -> Result[Option[TimerBook], String] {
    if book.running.is_some() {
        return ok(none)
    }
    for job in book.items {
        if job.provider != provider or job.model != model or job.due > now {
            continue
        }
        var later = book.items.filter(|t| t.id != job.id)
        var next = job
        if job.period > 0 {
            const interval = job.period * 60000
            const plan = jobs.Schedule {
                origin_ms: job.due,
                interval_ms: interval,
                policy: jobs.Missed.latest,
            }
            const batch = plan.due(now_ms: now, through: -1) else {
                return err("定时任务时间无效。")
            }
            if batch.through >= (9223372036854775807 - job.due) / interval {
                return err("下一次执行时间超出范围。")
            }
            set next.due = job.due + ((batch.through + 1) * interval)
            later.push(next)
        } else if not job.daily.is_empty() {
            set next.due = next_day(job.daily)?
            later.push(next)
        }
        return ok(some(TimerBook { format: 2, items: later, running: some(job) }))
    }
    return ok(none)
}
