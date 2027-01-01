use std.math
use std.text

fn money(x: F64) -> String {
    return text.fixed(x: x, digits: 2)
}

test "小数按固定位数写出" {
    expect money(12.5) == "12.50"
    expect money(0.0) == "0.00"
    expect money(-0.0) == "0.00"
    expect money(1.005) == "1.01"
    expect money(2.675) == "2.68"
    expect money(-1.005) == "-1.01"
    expect money(0.005) == "0.01"
    expect money(0.004999) == "0.00"
    expect money(-0.004) == "0.00"
    expect money(999.995) == "1000.00"
    expect money(0.1 + 0.2) == "0.30"
    expect money(1e21) == "1000000000000000000000.00"
    expect money(1.5e-7) == "0.00"
    expect money(9007199254740993.0) == "9007199254740992.00"
    expect text.fixed(x: 1.5e-7, digits: 8) == "0.00000015"
    expect text.fixed(x: 1.5e-7, digits: 7) == "0.0000002"
    expect text.fixed(x: 5e-324, digits: 2) == "0.00"
    expect text.fixed(x: 1e-5, digits: 5) == "0.00001"
    expect text.fixed(x: 2.5, digits: 0) == "3"
    expect text.fixed(x: 0.4, digits: 0) == "0"
    expect text.fixed(x: -0.5, digits: 0) == "-1"
    expect text.fixed(x: 1234.5, digits: -2) == "1200"
    expect text.fixed(x: 1250.0, digits: -2) == "1300"
    expect text.fixed(x: 49.9, digits: -2) == "0"
    expect text.fixed(x: 50.0, digits: -2) == "100"
    expect text.fixed(x: 0.0 / 0.0, digits: 2) == "nan"
    expect text.fixed(x: -1.0 / 0.0, digits: 2) == "-inf"
}

test "千分位" {
    expect text.thousands("0") == "0"
    expect text.thousands("999") == "999"
    expect text.thousands("1000") == "1,000"
    expect text.thousands("-1234567.891") == "-1,234,567.891"
    expect text.thousands("+123456") == "+123,456"
    expect text.thousands("\{-9223372036854775807}") == "-9,223,372,036,854,775,807"
    expect text.thousands("12345元") == "12,345元"
    expect text.thousands("") == ""
    expect text.thousands("-") == "-"
    expect text.thousands("约1000") == "约1000"
    expect text.thousands("nan") == "nan"
}

test "左右补齐" {
    expect text.pad_left(s: "7", width: 3, fill: '0') == "007"
    expect text.pad_left(s: "1234", width: 3, fill: '0') == "1234"
    expect text.pad_left(s: "猫", width: 3, fill: '犬') == "犬犬猫"
    expect text.pad_right(s: "猫", width: 3, fill: '.') == "猫.."
    expect text.pad_right(s: "", width: 2, fill: ' ') == "  "
    expect text.pad_right(s: "abc", width: -1, fill: ' ') == "abc"
}

test "按位数取整" {
    expect math.round_to(x: 1.005, digits: 2) == 1.01
    expect math.round_to(x: -2.5, digits: 0) == -3.0
    expect math.round_to(x: 1250.0, digits: -2) == 1300.0
    expect math.round_to(x: 1.7976931348623157e308, digits: 2) == 1.7976931348623157e308
    expect math.round_to(x: 5e-324, digits: 400) == 5e-324
    expect math.floor_to(x: 1.29, digits: 1) == 1.2
    expect math.floor_to(x: -1.21, digits: 1) == -1.3
    expect math.floor_to(x: 1.2, digits: 1) == 1.2
    expect math.floor_to(x: 199.0, digits: -2) == 100.0
    expect math.ceil_to(x: 1.21, digits: 1) == 1.3
    expect math.ceil_to(x: -1.29, digits: 1) == -1.2
    expect math.ceil_to(x: 0.0001, digits: 2) == 0.01
    expect math.trunc_to(x: 1.29, digits: 1) == 1.2
    expect math.trunc_to(x: -1.29, digits: 1) == -1.2
    expect math.trunc_to(x: 0.99, digits: 0) == 0.0
    expect "\{math.round_to(x: 0.0 / 0.0, digits: 2)}" == "nan"
    expect math.floor_to(x: 1.0 / 0.0, digits: 2) == 1.0 / 0.0
}

test "字符的类别" {
    expect "aé汉あªǅ".chars().filter(|c| not text.is_letter(c)).is_empty()
    expect "1٣²Ⅷ_ 。😀".chars().filter(|c| text.is_letter(c)).is_empty()
    expect text.from_chars("0９٣²Ⅷ½a".chars().filter(|c| text.is_digit(c))) == "0９٣"
    expect "\{text.from_code(0x3000).unwrap_or('x')}\{text.from_code(0xa0).unwrap_or('x')}\t\r\n ".chars().filter(
        |c| not text.is_space(c),
    ).is_empty()
    expect not text.is_space('_')
    expect text.from_chars("aBéÉǅ汉1".chars().filter(|c| text.is_upper(c))) == "BÉ"
    expect text.from_chars("aBéÉǅ汉1".chars().filter(|c| text.is_lower(c))) == "aé"
}

test "按看得见的字切开" {
    expect text.graphemes("") == []
    expect text.graphemes("a\r\n汉") == ["a", "\r\n", "汉"]
    const family = "👨‍👩‍👧"
    const flag = "🇯🇵"
    const accent = text.nfd("é")
    expect text.graphemes("\{family}\{flag}\{accent}") == [family, flag, accent]
    expect family.chars().len() == 5
    expect text.join(parts: text.graphemes("x\{accent}").reversed(), sep: "") == "\{accent}x"
}

test "规范化" {
    expect text.nfd("é").chars().len() == 2
    expect text.nfc(text.nfd("é")) == "é"
    expect text.nfc("é") == "é"
    expect text.nfd("가").chars().len() == 2
    expect text.nfc("ﬁ１") == "ﬁ１"
    expect text.nfkc("ﬁ１Ａ") == "fi1A"
    expect text.nfkd("é１").chars().len() == 3
    expect text.nfc("") == ""
}
