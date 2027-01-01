use std.date
use std.json
use std.text
use std.time

fn at(s: String) -> date.DateTime {
    const d = date.parse(s) else |e| {
        fail("\{s}：\{e}")
    }
    return d
}

fn day(d: date.DateTime) -> String {
    return d.format("YYYY-MM-DD")
}

fn full(d: date.DateTime) -> String {
    return d.format("YYYY-MM-DD HH:mm:ss.SSS")
}

fn beijing() -> date.Zone {
    return date.Zone.fixed(minutes: 480)
}

test "时刻和日期互相转换" {
    const zero = time.Instant { unix_ns: 0 }
    expect full(date.from_instant(t: zero, zone: date.Zone.utc)) == "1970-01-01 00:00:00.000"
    expect full(date.from_instant(t: zero, zone: beijing())) == "1970-01-01 08:00:00.000"
    expect full(
        date.from_instant(t: zero, zone: date.Zone.fixed(minutes: -210)),
    ) == "1969-12-31 20:30:00.000"
    expect full(
        date.from_instant(t: time.Instant { unix_ns: -1 }, zone: date.Zone.utc),
    ) == "1969-12-31 23:59:59.999"
    // 两头。
    const last = time.Instant { unix_ns: 9223372036854775807 }
    const first = time.Instant { unix_ns: -9223372036854775807 - 1 }
    for t in [zero, last, first] {
        for zone in [date.Zone.utc, beijing(), date.Zone.fixed(minutes: -720), date.Zone.local] {
            expect date.from_instant(t: t, zone: zone).to_instant(zone) == some(t)
            expect date.parse_instant(s: date.iso(t: t, zone: zone), zone: date.Zone.utc) == ok(t)
        }
    }
    expect date.from_instant(
        t: last,
        zone: date.Zone.utc,
    ).add(1ns).to_instant(date.Zone.utc) == none
    expect date.from_instant(
        t: first,
        zone: date.Zone.utc,
    ).add(0s - 1ns).to_instant(date.Zone.utc) == none
    expect at("9999-12-31").to_instant(date.Zone.utc) == none
    // 测试里的时钟从 2000 年开始，本机时区是 UTC。
    expect day(date.now(date.Zone.local)) == "2000-01-01"
}

test "真有的日子" {
    expect date.of(year: 2024, month: 2, day: 29).is_some()
    expect date.of(year: 2023, month: 2, day: 29) == none
    expect date.of(year: 1900, month: 2, day: 29) == none
    expect date.of(year: 2000, month: 2, day: 29).is_some()
    expect date.of(year: 2024, month: 13, day: 1) == none
    expect date.of(year: 2024, month: 0, day: 1) == none
    expect date.of(year: 2024, month: 4, day: 31) == none
    expect date.of(year: 2024, month: 4, day: 0) == none
    expect at("2026-12-23").at(hour: 24, minute: 0, second: 0) == none
    expect at("2026-12-23").at(hour: 9, minute: 5, second: 0) == some(at("2026-12-23 09:05"))
}

test "加减和比较" {
    expect day(at("2026-12-23").add_days(9)) == "2027-01-01"
    expect day(at("2024-03-01").add_days(-1)) == "2024-02-29"
    expect day(at("2026-01-31").add_months(1)) == "2026-02-28"
    expect day(at("2024-01-31").add_months(1)) == "2024-02-29"
    expect day(at("2026-01-15").add_months(-13)) == "2024-12-15"
    expect day(at("2026-11-30").add_months(1)) == "2026-12-30"
    expect full(at("2026-12-31 23:59:59.5").add(500ms)) == "2027-01-01 00:00:00.000"
    expect full(at("2026-01-01").add(0s - 1ms)) == "2025-12-31 23:59:59.999"
    expect full(at("2026-01-01 10:00").add(49h)) == "2026-01-03 11:00:00.000"
    expect at("2026-12-23 23:00").days_until(at("2027-01-01 01:00")) == 9
    expect at("2027-01-01").days_until(at("2026-12-23")) == -9
    expect at("2026-12-23").weekday() == 3
    expect at("2026-12-27").weekday() == 7
    expect at("1969-12-28").weekday() == 7
    expect at("2026-12-23 09:05").is_before(at("2026-12-23 09:06"))
    expect not at("2026-12-23").is_before(at("2026-12-23"))
    expect not at("2026-12-24 00:00").is_before(at("2026-12-23 09:06"))
}

test "写出" {
    const d = at("2026-01-05 09:05:03.007")
    expect d.format("YYYY-MM-DDTHH:mm:ss.SSS") == "2026-01-05T09:05:03.007"
    expect d.format("YY/M/D H:m:s") == "26/1/5 9:5:3"
    expect d.format("YYYY年M月D日 HH:mm") == "2026年1月5日 09:05"
    expect d.format("[Day] D [of] M") == "Day 5 of 1"
    expect d.format("[]") == ""
    expect d.format("") == ""
    expect date.of(year: 7, month: 1, day: 1).unwrap_or(d).format("YYYY YY") == "0007 07"
    expect date.of(year: 12345, month: 1, day: 1).unwrap_or(d).format("YYYY YY") == "12345 45"
    expect date.of(year: -44, month: 3, day: 15).unwrap_or(d).format("YYYY-MM-DD") == "-0044-03-15"
}

test "读入" {
    expect date.parse("2026-12-23") == ok(at("2026-12-23 00:00:00"))
    expect full(at("2026-12-23T09:05:30.25")) == "2026-12-23 09:05:30.250"
    expect at("2026-12-23 09:05:30.1234567899").ns == 123456789
    expect date.parse("2026-2-3").is_err()
    expect date.parse("2026-02-30") == err(date.DateErr.not_real)
    expect date.parse("2026-02-03 24:00") == err(date.DateErr.not_real)
    expect date.parse("").is_err()
    expect date.parse(" 2026-02-03").is_err()
    expect date.parse("2026-02-03 ").is_err()
    expect date.parse("2026-02-03 09").is_err()
    expect date.parse("2026-02-03 09:05:30.").is_err()
    expect date.parse("2026-02-03x") == err(date.DateErr.syntax(column: 11, reason: "there is extra text at the end"))
    expect date.parse("2026-02-03T09:05Z").is_err()
    expect date.parse("２０２６-02-03").is_err()
}

test "按格式读入" {
    expect date.parse_as(s: "2026/1/5", pattern: "YYYY/M/D") == ok(at("2026-01-05"))
    expect date.parse_as(s: "2026/11/25", pattern: "YYYY/M/D") == ok(at("2026-11-25"))
    expect date.parse_as(
        s: "2026年1月5日 9点5分",
        pattern: "YYYY年M月D日 H点m分",
    ) == ok(at("2026-01-05 09:05"))
    expect date.parse_as(s: "20260105", pattern: "YYYYMMDD") == ok(at("2026-01-05"))
    expect date.parse_as(s: "09:05", pattern: "HH:mm") == ok(at("2000-01-01 09:05"))
    expect date.parse_as(s: "02-29", pattern: "MM-DD") == ok(at("2000-02-29"))
    expect date.parse_as(s: "26-01-05", pattern: "YY-MM-DD") == ok(at("2026-01-05"))
    expect date.parse_as(s: "at 12", pattern: "[at] HH") == ok(at("2000-01-01 12:00"))
    expect date.parse_as(s: "2026/1/5", pattern: "YYYY/MM/DD").is_err()
    expect date.parse_as(s: "2026/13/5", pattern: "YYYY/M/D") == err(date.DateErr.not_real)
    expect date.parse_as(s: "2026/1/5x", pattern: "YYYY/M/D").is_err()
}

test "时刻的读写" {
    const t = date.parse_instant(s: "2026-12-23T01:05:00Z", zone: date.Zone.local) else {
        fail("读不出")
    }
    for s in [
        "2026-12-23T09:05:00+08:00",
        "2026-12-23 09:05+0800",
        "2026-12-23T09:05+08",
        "2026-12-22T20:35:00-04:30",
        "2026-12-23t01:05z",
    ] {
        expect date.parse_instant(s: s, zone: date.Zone.local) == ok(t)
    }
    expect date.parse_instant(s: "2026-12-23 09:05", zone: beijing()) == ok(t)
    expect date.iso(t: t, zone: date.Zone.utc) == "2026-12-23T01:05:00Z"
    expect date.iso(t: t, zone: beijing()) == "2026-12-23T09:05:00+08:00"
    expect date.iso(t: t, zone: date.Zone.fixed(minutes: -270)) == "2026-12-22T20:35:00-04:30"
    expect date.iso(
        t: time.Instant { unix_ns: 1_500_000_000 },
        zone: date.Zone.utc,
    ) == "1970-01-01T00:00:01.500Z"
    expect date.iso(
        t: time.Instant { unix_ns: 1_000_001_000 },
        zone: date.Zone.utc,
    ) == "1970-01-01T00:00:01.000001Z"
    expect date.iso(
        t: time.Instant { unix_ns: 1 },
        zone: date.Zone.utc,
    ) == "1970-01-01T00:00:00.000000001Z"
    expect date.parse_instant(
        s: "3000-01-01T00:00:00Z",
        zone: date.Zone.utc,
    ) == err(date.DateErr.out_of_range)
    expect date.parse_instant(s: "2026-12-23T01:05:00+8", zone: date.Zone.utc).is_err()
    expect date.parse_instant(
        s: "2026-12-23T01:05:00+24:00",
        zone: date.Zone.utc,
    ) == err(date.DateErr.not_real)
    expect date.parse_instant(s: "2026-12-23T01:05:00+08:00x", zone: date.Zone.utc).is_err()
}

/// 记着一个日期。
strand Diary @1 {
    keep last: date.DateTime = date.DateTime {
        year: 2026,
        month: 1,
        day: 31,
        hour: 0,
        minute: 0,
        second: 0,
        ns: 0,
    }

    /// 往后一个月，返回那天。
    tool next_month() -> date.DateTime {
        set last = last.add_months(1)
        return last
    }
}

fn load(body: String) -> Result[date.DateTime, json.JsonErr] {
    return json.decode(body)
}

test "存起来、编码成 JSON" {
    const diary = weave Diary
    expect diary.next_month() == at("2026-02-28")
    expect diary.next_month() == at("2026-03-28")
    const body = json.encode(at("2026-12-23 09:05"))
    expect body == "{\"year\":2026,\"month\":12,\"day\":23,\"hour\":9,\"minute\":5,\"second\":0,\"ns\":0}"
    expect load(body) == ok(at("2026-12-23 09:05"))
    const wrong = text.replace(s: body, old: "12", new: "13")
    expect load(wrong) == err(
        json.JsonErr.out_of_range(path: "$.month", want: "1..=12"),
    )
}
