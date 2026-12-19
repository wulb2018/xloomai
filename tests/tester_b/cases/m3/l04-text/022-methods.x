// case: String 的常用方法能降级
// stage: lower
// expect: ok
fn f() -> Bool {
    const s = "Hello"
    const parts = s.split(sep: "l")
    const cs = s.chars()
    const bs = s.bytes()
    return s.len() > 0 and not s.is_empty() and s.starts_with(prefix: "He") and s.ends_with(suffix: "lo") and s.contains(part: "ell") and parts.len() > 0 and cs.len() > 0 and bs.len() > 0
}
