// case: 001-100-col-and-author-nl
// stage: fmt
// expect: ok

/// 正好 100 字符（含汉字按 1 计、行尾注释不计）不折；101 字符折；作者开括号后换行保持。
fn wrap_bounds() -> I64 {
    // 下面这行正好 100 个字符（不含行尾注释）
    const exact100 = call_fn(first_arg: "一二三四五六七八九十", second_arg: "1234567890123456789012345678901") // 注释不算
    // 下面这行 101 个字符
    const over_101 = call_fn(first_arg: "一二三四五六七八九十", second_arg: "12345678901234567890123456789012")
    // 作者在开括号后换行 -> 保持折开
    const keep_open = f(
        a: 1,
        b: 2
    )
    // 作者在别处换行 -> 合并成一行
    const collapse = f(a: 1,
        b: 2)
    return 0
}
