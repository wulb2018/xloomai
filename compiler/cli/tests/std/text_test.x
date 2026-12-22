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
