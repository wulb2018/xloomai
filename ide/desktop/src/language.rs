//! 语言跟随桌面进程，保存的新选择在下次启动时使用。
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
    sync::{Mutex, OnceLock},
};
use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};

/// lang-12 做完以前，发布版只有中文。
pub const ENGLISH: bool = cfg!(debug_assertions);

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Choice {
    Auto,
    Zh,
    En,
}

#[derive(Deserialize, Serialize)]
struct Settings {
    language: Choice,
}

fn read(base: &Path) -> Option<Choice> {
    let mut data = Vec::new();
    fs::File::open(base.join("language.json"))
        .ok()?
        .take(4097)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() > 4096 {
        return None;
    }
    Some(serde_json::from_slice::<Settings>(&data).ok()?.language)
}

fn write(base: &Path, language: Choice) -> io::Result<()> {
    fs::create_dir_all(base)?;
    let mut temp = tempfile::NamedTempFile::new_in(base)?;
    temp.write_all(&serde_json::to_vec(&Settings { language })?)?;
    temp.as_file().sync_all()?;
    temp.persist(base.join("language.json"))?;
    Ok(())
}

fn system() -> String {
    let mut name = [0u16; 85];
    // 取界面语言，不受区域格式（日期、货币等）的选择影响。
    let n = unsafe {
        LCIDToLocaleName(
            GetUserDefaultUILanguage().into(),
            name.as_mut_ptr(),
            name.len() as i32,
            0,
        )
    };
    String::from_utf16_lossy(&name[..n.saturating_sub(1).max(0) as usize])
}

struct Session {
    english: bool,
    saved: Mutex<Choice>,
}

impl Session {
    fn start(base: &Path, locale: &str) -> Self {
        let selected = read(base).unwrap_or(Choice::Auto);
        let english = ENGLISH
            && match selected {
                Choice::En => true,
                Choice::Zh => false,
                Choice::Auto => !locale.to_ascii_lowercase().starts_with("zh"),
            };
        Self {
            english,
            saved: Mutex::new(selected),
        }
    }

    fn message(&self, base: &Path, change: Option<&Value>) -> Value {
        let mut saved = self.saved.lock().unwrap();
        let mut failed = false;
        if let Some(value) = change.filter(|_| ENGLISH) {
            match serde_json::from_value::<Choice>(value.clone()) {
                Ok(v) if write(base, v).is_ok() => *saved = v,
                _ => failed = true,
            }
        }
        json!({"event":"language","enabled":ENGLISH,"language":*saved,"failed":failed})
    }
}

fn session() -> &'static Session {
    static START: OnceLock<Session> = OnceLock::new();
    START.get_or_init(|| Session::start(&crate::place::base(), &system()))
}

pub fn english() -> bool {
    static EN: OnceLock<bool> = OnceLock::new();
    *EN.get_or_init(|| session().english && std::env::current_exe().is_ok_and(|exe| {
        const FILE: &str = "en/xide.Settings.xs";
        if crate::package::embedded(&exe) {
            crate::package::member(&exe, FILE, 64 << 20).is_ok()
        } else {
            exe.with_file_name(FILE).is_file()
        }
    }))
}

pub fn image(bin: &Path, name: &str) -> std::path::PathBuf {
    if english() { bin.join("en").join(name) } else { bin.join(name) }
}

pub fn message(change: Option<&Value>) -> Value {
    session().message(&crate::place::base(), change)
}

#[cfg(test)]
pub fn test_start(base: &Path) -> bool {
    Session::start(base, "en-US").english
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_and_fallback() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path();
        let data = base.join("language.json");
        let original = b"{\"selected\":\"\",\"profiles\":{}}";
        fs::write(base.join("settings.json"), original).unwrap();
        for bytes in [
            None,
            Some("{"),
            Some(r#"{"language":"fr"}"#),
            Some("\"fr\""),
            Some(&" ".repeat(4097)),
        ] {
            if let Some(s) = bytes {
                fs::write(&data, s).unwrap();
            }
            for (lang, expected) in [("zh-Hans", false), ("en-GB", ENGLISH)] {
                let s = Session::start(base, lang);
                assert_eq!(s.english, expected);
                assert_eq!(s.message(base, None)["language"], "auto");
            }
            assert_eq!(fs::read_to_string(&data).ok().as_deref(), bytes);
        }
        write(base, Choice::En).unwrap();
        let s = Session::start(base, "zh-CN");
        assert_eq!(s.english, ENGLISH);
        assert_eq!(s.message(base, None)["enabled"], ENGLISH);
        let msg = s.message(base, Some(&json!("zh")));
        assert_eq!(msg["enabled"], ENGLISH);
        assert_eq!(s.english, ENGLISH);
        assert_eq!(
            read(base),
            Some(if ENGLISH { Choice::Zh } else { Choice::En })
        );
        assert!(!Session::start(base, "en-US").english);
        if ENGLISH {
            assert_eq!(s.message(base, Some(&json!("fr")))["failed"], true);
            assert_eq!(s.message(base, Some(&json!("auto")))["language"], "auto");
            assert!(Session::start(base, "en-US").english);
        }
        assert_eq!(fs::read(base.join("settings.json")).unwrap(), original);
    }

    #[test]
    fn generated_pages_match() {
        use std::process::Command;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for python in ["python", "python3"] {
            match Command::new(python)
                .current_dir(&root)
                .args(["-X", "utf8", "tools/ide_text.py", "check"])
                .status()
            {
                Ok(status) => {
                    assert!(status.success());
                    return;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => panic!("{e}"),
            }
        }
    }
}
