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
