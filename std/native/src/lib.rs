//! XIR 12.3 与标准库的原生操作。字符串归属及跨 ABI 读写留给宿主。
#![deny(unsafe_code)] // 只有 zone.rs 要调用系统的函数。

mod hash;
mod random;
mod zone;

pub use hash::{hash_hmac_sha256, hash_sha256};
pub use random::random_system_seed;
pub use zone::date_offset_at;

use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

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

/// 一个字符的类别。大小写和数字都只看 Unicode 的总类别，所以大写、小写的一定是字母，
/// 带圈的数字、罗马数字不算数字。空白和 `trim` 一样看 White_Space。
pub fn text_is(what: &str, c: char) -> Option<bool> {
    use unicode_properties::{GeneralCategory as Of, GeneralCategoryGroup, UnicodeGeneralCategory};
    Some(match what {
        "letter" => c.general_category_group() == GeneralCategoryGroup::Letter,
        "digit" => c.general_category() == Of::DecimalNumber,
        "space" => c.is_whitespace(),
        "upper" => c.general_category() == Of::UppercaseLetter,
        "lower" => c.general_category() == Of::LowercaseLetter,
        _ => return None,
    })
}

/// 按看得见的一个字切开（扩展字素簇）。表情、国旗、带附加符号的字母、`\r\n` 各算一个。
pub fn text_graphemes(s: &str) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    s.graphemes(true).map(str::to_owned).collect()
}

/// `form` 从 0 到 3 依次是 NFC、NFD、NFKC、NFKD，别的是 `None`。
pub fn text_normalize(s: &str, form: i64) -> Option<String> {
    use unicode_normalization::UnicodeNormalization;
    // 多数文字全是 ASCII，四种写法都不变。
    if (0..4).contains(&form) && s.is_ascii() {
        return Some(s.to_owned());
    }
    Some(match form {
        0 => s.nfc().collect(),
        1 => s.nfd().collect(),
        2 => s.nfkc().collect(),
        3 => s.nfkd().collect(),
        _ => return None,
    })
}

/// 二元函数保留 X 参数顺序，atan2 的第一个参数是纵坐标。
pub fn math(name: &str, first: f64, second: f64) -> Option<f64> {
    Some(match name {
        "sqrt" => first.sqrt(),
        "exp" => first.exp(),
        "ln" => first.ln(),
        "log10" => first.log10(),
        "sin" => first.sin(),
        "cos" => first.cos(),
        "tan" => first.tan(),
        "abs" => first.abs(),
        "pow" => first.powf(second),
        "atan2" => first.atan2(second),
        _ => return None,
    })
}

/// std.text 的语法比 Rust 的浮点解析器窄。整数部分、小数点后和指数中都要求有数字。
pub fn text_float_ok(s: &str) -> bool {
    if matches!(s, "inf" | "+inf" | "-inf" | "nan") {
        return true;
    }
    fn digits(s: &str) -> Option<&str> {
        let rest = s.trim_start_matches(|c: char| c.is_ascii_digit());
        (rest.len() < s.len()).then_some(rest)
    }
    fn unsigned(s: &str) -> &str {
        s.strip_prefix(['+', '-']).unwrap_or(s)
    }
    let Some(mut rest) = digits(unsigned(s)) else {
        return false;
    };
    if let Some(fraction) = rest.strip_prefix('.') {
        let Some(after) = digits(fraction) else {
            return false;
        };
        rest = after;
    }
    if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
        return digits(unsigned(exponent)) == Some("");
    }
    rest.is_empty()
}

/// 正常由 parse_float 在 float_ok 成功后调用。独立校验以保护手写 XIR 的调用。
pub fn text_float_of(s: &str) -> Option<f64> {
    if !text_float_ok(s) {
        return None;
    }
    s.parse().ok()
}

/// 先以宽整数取符号，超出 I64 的系统时刻饱和到相应端点。
pub fn time_now_ns() -> i64 {
    let ns = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(t) => t.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    };
    ns.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// 所有运行时实例共用一个进程内起点，系统时间调整不影响间隔。
pub fn time_mono_ns() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START
        .get_or_init(Instant::now)
        .elapsed()
        .as_nanos()
        .min(i64::MAX as u128) as i64
}

/// 对 Bytes 只做 UTF-8 检查，合法的 U+0000 也允许出现。
pub fn text_utf8_ok(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok()
}

/// 按不合法的 UTF-8 片段替换，每段一个 U+FFFD。
pub fn text_decode_lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
