//! XIR 12.3 的原生操作。字符串归属及跨 ABI 读写留给宿主。
#![forbid(unsafe_code)]

pub fn fmt_f32(x: f32) -> String {
    if x.is_nan() {
        "nan".into()
    } else {
        format!("{x:?}")
    }
}
pub fn fmt_f64(x: f64) -> String {
    if x.is_nan() {
        "nan".into()
    } else {
        format!("{x:?}")
    }
}
pub fn str_trim(s: &str) -> String {
    s.trim().to_owned()
}
pub fn str_upper(s: &str) -> String {
    s.to_uppercase()
}
pub fn str_lower(s: &str) -> String {
    s.to_lowercase()
}
