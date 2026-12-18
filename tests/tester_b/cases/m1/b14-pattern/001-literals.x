// case: 模式可以是通配符、整数、负数、字符串、字符和布尔
// stage: syntax
// expect: ok
fn f(x: I64) -> I64 {
    return match x {
        _ => 0
        1 => 1
        -2 => 2
        "a" => 3
        'b' => 4
        true => 5
        false => 6
        other => other
    }
}
