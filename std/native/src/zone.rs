//! 本机的时区（std.date）。规则由系统给：Windows 问 kernel32，别的系统问 C 库。
#![allow(unsafe_code)]

/// 从 1970-01-01 00:00:00 UTC 起第 `seconds` 秒时，本机的时间比 UTC 早多少秒。问不到时是 0。
pub fn date_offset_at(seconds: i64) -> i64 {
    system::offset_at(seconds).unwrap_or(0)
}

#[cfg(windows)]
mod system {
    use std::ptr::null;

    /// 1601-01-01 到 1970-01-01 的秒数。
    const START: i64 = 11_644_473_600;
    /// 9999-12-31。再往后系统也没有别的规则。
    const LAST: i64 = 253_402_214_400;

    #[repr(C)]
    #[derive(Default)]
    struct SystemTime([u16; 8]);

    /// 低 32 位在前。
    #[repr(C)]
    #[derive(Default)]
    struct FileTime(u32, u32);

    #[link(name = "kernel32")]
    extern "system" {
        fn FileTimeToSystemTime(from: *const FileTime, to: *mut SystemTime) -> i32;
        fn SystemTimeToFileTime(from: *const SystemTime, to: *mut FileTime) -> i32;
        /// 时区给空指针，就是现在的时区，每一年用那一年的规则。
        fn SystemTimeToTzSpecificLocalTimeEx(
            zone: *const u8,
            from: *const SystemTime,
            to: *mut SystemTime,
        ) -> i32;
    }

    pub fn offset_at(seconds: i64) -> Option<i64> {
        // 两头各留一天，换成本机时间以后也不出范围。
        let seconds = seconds.clamp(86_400 - START, LAST);
        let ticks = ((seconds + START) * 10_000_000) as u64;
        let (mut utc, mut local, mut back) = (
            SystemTime::default(),
            SystemTime::default(),
            FileTime::default(),
        );
        let from = FileTime(ticks as u32, (ticks >> 32) as u32);
        // 安全：指针都指向上面的局部变量，大小和系统规定的一样。
        let ok = unsafe {
            FileTimeToSystemTime(&from, &mut utc) != 0
                && SystemTimeToTzSpecificLocalTimeEx(null(), &utc, &mut local) != 0
                && SystemTimeToFileTime(&local, &mut back) != 0
        };
        let there = (u64::from(back.1) << 32 | u64::from(back.0)) as i64;
        ok.then_some(there / 10_000_000 - START - seconds)
    }
}

#[cfg(not(windows))]
mod system {
    use std::ffi::{c_char, c_int, c_long};

    #[repr(C)]
    struct Tm {
        /// 秒、分、时、日、月、年、星期、一年里的第几天、夏令时。
        fields: [c_int; 9],
        offset: c_long,
        name: *const c_char,
    }

    extern "C" {
        fn tzset();
        fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
    }

    pub fn offset_at(seconds: i64) -> Option<i64> {
        let mut out = Tm {
            fields: [0; 9],
            offset: 0,
            name: std::ptr::null(),
        };
        // 安全：指针都指向局部变量，`Tm` 和 C 库（glibc、musl）的 `struct tm` 布局一样。
        // `localtime_r` 不一定重新读时区设置，先叫一次 `tzset`。
        let ok = unsafe {
            tzset();
            !localtime_r(&seconds, &mut out).is_null()
        };
        ok.then_some(out.offset)
    }
}

#[cfg(test)]
mod tests {
    use super::date_offset_at;

    /// 不知道测试的机器在哪个时区，只查合不合理。
    #[test]
    fn offsets_are_plausible() {
        for year in -400..9000 {
            let seconds = year * 31_556_952 + 86_400 * 200;
            let offset = date_offset_at(seconds);
            assert!(offset.abs() < 16 * 3600, "{seconds} {offset}");
        }
        for seconds in [i64::MIN, i64::MAX] {
            assert!(date_offset_at(seconds).abs() < 16 * 3600);
        }
        // 现在用的时区，都差整数个一刻钟。
        assert_eq!(date_offset_at(1_800_000_000) % 900, 0);
    }
}
