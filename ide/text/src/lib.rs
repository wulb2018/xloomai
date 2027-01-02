//! 界面语言在启动时选定。译文静态内嵌，缺项保留原文。
use std::{collections::HashMap, sync::OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Zh,
    En,
}

static LANGUAGE: OnceLock<Lang> = OnceLock::new();

pub fn set(lang: Lang) {
    let _ = LANGUAGE.set(lang);
}

pub fn english() -> bool {
    LANGUAGE.get() == Some(&Lang::En)
}

pub fn system() -> Lang {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        // LANGID 的低十位是主语言，中文各地区相同。
        if unsafe { GetUserDefaultUILanguage() } & 0x3ff == 4 {
            return Lang::Zh;
        }
    }
    #[cfg(not(windows))]
    for name in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(s) = std::env::var(name) {
            if s.is_empty() {
                continue;
            }
            if s.to_ascii_lowercase().starts_with("zh") {
                return Lang::Zh;
            }
            break;
        }
    }
    Lang::En
}

pub fn lookup(key: &'static str) -> &'static str {
    if !english() {
        return key;
    }
    static WORDS: OnceLock<HashMap<String, String>> = OnceLock::new();
    WORDS
        .get_or_init(|| serde_json::from_str(include_str!("../en.json")).unwrap_or_default())
        .get(key)
        .map(String::as_str)
        .unwrap_or(key)
}

// 只扫描模板。用户传入的文件名即使包含 {2} 也不能被再次插值。
pub fn fill(mut template: &str, values: &[String]) -> String {
    let mut result = String::new();
    while let Some((left, right)) = template.split_once('{') {
        result.push_str(left);
        if let Some((index, tail)) = right.split_once('}') {
            if let Some(value) = index
                .parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| values.get(i))
            {
                result.push_str(value);
                template = tail;
                continue;
            }
        }
        result.push('{');
        template = right;
    }
    result.push_str(template);
    result
}

#[macro_export]
macro_rules! t {
    ($key:literal) => { $crate::lookup($key) };
    ($key:literal, $($arg:expr),+ $(,)?) => {
        $crate::fill($crate::lookup($key), &[$(format!("{}", $arg)),+])
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn english_and_fallback() {
        super::set(super::Lang::En);
        assert_eq!(t!("无效命令"), "Invalid command");
        assert_eq!(t!("读不了 {1}：{2}", "{2}", "why"), "读不了 {2}：why");
    }

    #[test]
    fn slots() {
        assert_eq!(super::fill("{2} {1}", &["a".into(), "b".into()]), "b a");
    }
}
