//! 本地时间。只用到年月日、时分和星期，不值得为它加一个库。

use std::time::{SystemTime, UNIX_EPOCH};

const DAY: i64 = 86_400;

/// 1970 年以来的秒数。
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// 本地时间比世界时间早多少秒。
#[cfg(windows)]
fn ahead() -> i64 {
    use windows_sys::Win32::System::Time::*;
    let mut zone = TIME_ZONE_INFORMATION::default();
    let summer = unsafe { GetTimeZoneInformation(&mut zone) } == 2;
    let extra = if summer { zone.DaylightBias } else { zone.StandardBias };
    -((zone.Bias + extra) as i64) * 60
}

#[cfg(not(windows))]
fn ahead() -> i64 {
    0
}

/// 写成给人看的样子：`2026-12-23 星期三 09:05`。
pub fn say(at: i64) -> String {
    say_in(at, ahead())
}

fn say_in(at: i64, ahead: i64) -> String {
    let local = at + ahead;
    let (days, second) = (local.div_euclid(DAY), local.rem_euclid(DAY));
    let (y, m, d) = date(days);
    // 1970-01-01 是星期四。
    let week = ["四", "五", "六", "日", "一", "二", "三"][days.rem_euclid(7) as usize];
    format!("{y}-{m:02}-{d:02} 星期{week} {:02}:{:02}", second / 3600, second / 60 % 60)
}

/// 1970-01-01 以后第几天是几月几号。
fn date(days: i64) -> (i64, i64, i64) {
    // 从 3 月 1 日开始算一年，闰日就排在最后，每 400 年一轮。
    let days = days + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let month = (5 * rest + 2) / 153;
    let d = rest - (153 * month + 2) / 5 + 1;
    let m = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + i64::from(m <= 2), m, d)
}

/// 下一个“每天几点几分”，`minute` 是当天的第几分钟。
pub fn next_daily(after: i64, minute: i64) -> i64 {
    next_daily_in(after, minute, ahead())
}

fn next_daily_in(after: i64, minute: i64, ahead: i64) -> i64 {
    let local = after + ahead;
    let today = local - local.rem_euclid(DAY) + minute * 60;
    (if today > local { today } else { today + DAY }) - ahead
}

/// `09:05` 是当天的第几分钟。
pub fn minute_of(text: &str) -> Option<i64> {
    let (h, m) = text.trim().split_once([':', '：'])?;
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(say_in(0, 0), "1970-01-01 星期四 00:00");
        assert_eq!(say_in(1_709_164_800, 0), "2024-02-29 星期四 00:00");
        assert_eq!(say_in(1_798_761_540, 8 * 3600), "2027-01-01 星期五 07:59");
        assert_eq!(say_in(951_782_399, 0), "2000-02-28 星期一 23:59");
    }

    #[test]
    fn daily() {
        let east = 8 * 3600;
        // 本地时间 1970-01-01 08:00。
        assert_eq!(next_daily_in(0, 9 * 60, east), 3600);
        assert_eq!(next_daily_in(0, 8 * 60, east), DAY);
        assert_eq!(minute_of("09:05"), Some(545));
        assert_eq!(minute_of("24:00"), None);
        assert_eq!(minute_of("九点"), None);
    }
}
