// 几种错误并列时的 `match`（types.md 6.4、8.3）。

/// 甲的错误。
choice AErr {
    low
    high(n: I64)
}

/// 乙的错误，有一个分支和甲同名。
choice BErr {
    red
    low(why: String)
}

fn fails(n: I64) -> Result[I64, AErr | BErr | OverBudget | RangeErr] {
    if n == 0 {
        return err(AErr.low)
    }
    if n == 1 {
        return err(AErr.high(n: 7))
    }
    if n == 2 {
        return err(BErr.red)
    }
    if n == 3 {
        return err(BErr.low(why: "乙"))
    }
    const small = narrow[U8](n)?
    return ok(widen(small))
}

fn shown(n: I64) -> String {
    return match fails(n) {
        ok(v) => "\{v}"
        err(AErr.low) => "甲低"
        err(high(k)) => "甲高 \{k}"
        err(red) => "红"
        err(BErr.low(w)) => "乙低 \{w}"
        err(OverBudget) => "超预算"
        err(RangeErr) => "超范围"
    }
}

fn mixed(n: I64) -> Result[I64, BErr | String] {
    if n == 0 {
        return err("文字")
    }
    return err(BErr.red)
}

fn slow(n: I64) -> Result[I64, AErr] uses pay {
    if n == 0 {
        return err(AErr.low)
    }
    wait 50ms
    return ok(n)
}

fn plain(d: Duration) -> I64 uses pay {
    wait d
    return 1
}

fn paid(n: I64, limit: Duration) -> String uses pay {
    return match pay slow(n) within limit {
        ok(v) => "\{v}"
        err(low) => "低"
        err(high(_)) => "高"
        err(OverBudget) => "超预算"
    }
}

test "每一种都认得出" {
    expect shown(0) == "甲低"
    expect shown(1) == "甲高 7"
    expect shown(2) == "红"
    expect shown(3) == "乙低 乙"
    expect shown(5) == "5"
    expect shown(500) == "超范围"
}

test "夹着文字，用下划线兜底" {
    const a = match mixed(0) {
        ok(_) => ""
        err(red) => "红"
        err(_) => "别的"
    }
    expect a == "别的"
    const b = match mixed(1) {
        ok(_) => ""
        err(red) => "红"
        err(e) => "\{e}"
    }
    expect b == "红"
}

test "超出预算" {
    const a = pay paid(n: 0, limit: 1s) within 10s
    expect a == ok("低")
    const b = pay paid(n: 3, limit: 1s) within 10s
    expect b == ok("3")
    const c = pay paid(n: 3, limit: 10ms) within 10s
    expect c == ok("超预算")
    const only = match pay plain(50ms) within 5ms {
        ok(_) => false
        err(OverBudget) => true
    }
    expect only
}
