// 逐字遍历：不做列表，结果和先做成列表一样（types.md 附录 A）。

fn listed(s: String) -> List[Char] {
    const cs = s.chars()
    var out: List[Char] = []
    for c in cs {
        out.push(c)
    }
    return out
}

fn walked(s: String) -> List[Char] {
    var out: List[Char] = []
    for c in s.chars() {
        out.push(c)
    }
    return out
}

/// 等待以后接着走。
strand Reader @1 {
    var text: String = "甲乙丙"

    /// 一边走一边等，中途字段换成了别的。
    tool slow() -> String {
        var out = ""
        for c in text.chars() {
            wait 10ms
            set text = copy("换了")
            set out = "\{out}\{c}."
        }
        return "\{out} \{text}"
    }
}

test "一到四个字节的字符" {
    for s in [
        "",
        "a",
        "é",
        "汉",
        "😀",
        "a é汉😀z",
        "\u{7f}\u{80}\u{7ff}\u{800}\u{ffff}\u{10000}\u{10ffff}",
        "\0\n",
    ] {
        expect walked(s) == listed(s)
        expect s.chars().len() == listed(s).len()
    }
    expect "a é汉😀z".chars().len() == 6
}

test "提前离开和嵌套" {
    var out = ""
    for a in "一二三四".chars() {
        if a == '二' {
            continue
        }
        if a == '四' {
            break
        }
        for b in "xy".chars() {
            set out = "\{out}\{a}\{b} "
        }
    }
    expect out == "一x 一y 三x 三y "
}

test "走的是开始时的文字" {
    var s = "ab"
    var n = 0
    for c in s.chars() {
        set s = "\{s}\{c}"
        set n = n + 1
    }
    expect s == "abab"
    expect n == 2
}

test "中途等待，字段换了" {
    const r = weave Reader
    expect r.slow() == "甲.乙.丙. 换了"
}
