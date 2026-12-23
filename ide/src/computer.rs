//! 用户电脑上的文件和程序。每个文件夹、每个程序都要用户先同意。
//!
//! 这里也守着“代码只用 X 写”：不写别的语言的源文件，不启动别的语言的解释器、编译器和命令行。

use std::{
    fs,
    path::{Component, Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::{process, settings::home};

const MAX_TEXT: u64 = 400 * 1024;
const MAX_PICTURE: u64 = 8 * 1024 * 1024;

/// 用户同意过的，所有应用共用。
#[derive(Default, Serialize, Deserialize)]
pub struct Grants {
    /// 能看的文件夹，连同里面的。
    #[serde(default)]
    pub read: Vec<PathBuf>,
    /// 能改的文件夹。能改就能看。
    #[serde(default)]
    pub write: Vec<PathBuf>,
    /// 能启动的程序，全路径。
    #[serde(default)]
    pub run: Vec<PathBuf>,
    /// 能运行的命令，要在同一个文件夹里，一字不差。
    #[serde(default)]
    pub commands: Vec<Granted>,
    /// 能用的外面的工具，写成 `服务/工具`。
    #[serde(default)]
    pub tools: Vec<String>,
}

#[derive(PartialEq, Serialize, Deserialize)]
pub struct Granted {
    pub folder: PathBuf,
    pub command: String,
}

fn file() -> PathBuf {
    home().join("memory").join("grants.json")
}

impl Grants {
    pub fn load() -> Self {
        let text = fs::read_to_string(file()).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).expect("都能写成 JSON");
        fs::create_dir_all(home().join("memory"))
            .and_then(|()| fs::write(file(), text))
            .map_err(|e| format!("记不下你的同意：{e}"))
    }

    pub fn allows(&self, path: &Path, write: bool) -> bool {
        let inside = |list: &[PathBuf]| list.iter().any(|dir| path.starts_with(dir));
        inside(&self.write) || (!write && inside(&self.read))
    }
}

/// 放 key、密码和系统文件的地方，用户同意也不去。
const NEVER: [&str; 15] = [
    "appdata", ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".docker", ".git", "windows",
    "programdata", "$recycle.bin", "system volume information", ".claude", ".config",
    ".xloom",
];

/// 看起来像存着 key 的文件。
fn is_secret(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == ".env"
        || name.starts_with(".env.")
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.contains("credential")
        || [".pem", ".key", ".pfx", ".p12", ".kdbx", ".npmrc", ".netrc"].iter().any(|e| name.ends_with(e))
}

/// 命令里提到了可能放着密码的地方。认不全，只用来决定要不要多提醒一句。
pub fn may_show_secrets(command: &str) -> bool {
    let words = command.split(|c: char| c.is_whitespace() || "\\/\"'`=;:,|()[]{}$<>".contains(c));
    let places = &NEVER[..7];
    words.map(str::to_ascii_lowercase).any(|w| {
        w.ends_with("appdata") || places.contains(&w.as_str()) || [".claude", ".config", ".xloom"].contains(&w.as_str()) || is_secret(&w)
    })
}

/// 换成真正的路径：去掉 `..`，跟着链接走到底，再看能不能去。还不存在的文件看它的上一层。
pub fn real(path: &str) -> Result<PathBuf, String> {
    let given = Path::new(path.trim());
    if !given.is_absolute() {
        return Err(format!("`{path}` 要写全路径，例如 D:\\\\照片"));
    }
    if given.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("路径里不要写 `..`".into());
    }
    let full = match given.canonicalize() {
        Ok(full) => full,
        Err(_) => {
            let (Some(parent), Some(name)) = (given.parent(), given.file_name()) else {
                return Err(format!("没有 {path}"));
            };
            parent.canonicalize().map_err(|_| format!("没有 {}", parent.display()))?.join(name)
        }
    };
    let text = full.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    if text.starts_with(r"\\") || text.starts_with(r"UNC\") {
        return Err("不能用网络上的文件夹".into());
    }
    let full = PathBuf::from(text);
    for part in full.components() {
        let Component::Normal(name) = part else { continue };
        let name = name.to_string_lossy();
        // 开着流的写法 `a.txt:b` 会绕过后缀的检查。
        if NEVER.contains(&name.to_ascii_lowercase().as_str()) || name.contains(':') || is_secret(&name) {
            return Err(format!("不能用 {}：里面可能有系统文件或者密码", full.display()));
        }
    }
    if full.parent().is_none() {
        return Err("整个盘太大了，选里面的一个文件夹".into());
    }
    Ok(full)
}

/// 用户自己拖进来或者贴进来的：在哪里都行，只是不看存着 key 的文件。
pub fn given(path: &str) -> Result<PathBuf, String> {
    let full = Path::new(path.trim()).canonicalize().map_err(|_| format!("没有 {path}"))?;
    let text = full.to_string_lossy();
    let full = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text));
    let name = full.file_name().unwrap_or_default().to_string_lossy();
    if is_secret(&name) {
        return Err(format!("{name} 里可能有 key 或者密码，不能给大模型看"));
    }
    Ok(full)
}

pub fn list(dir: &Path) -> Result<String, String> {
    let failed = |e| format!("看不了 {}：{e}", dir.display());
    let mut lines = Vec::new();
    for e in fs::read_dir(dir).map_err(failed)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        lines.push(match e.metadata() {
            Ok(m) if m.is_dir() => format!("{name}\\"),
            Ok(m) => format!("{name}（{} 字节）", m.len()),
            Err(_) => name,
        });
    }
    lines.sort();
    let more = lines.len().saturating_sub(500);
    lines.truncate(500);
    if more > 0 {
        lines.push(format!("（还有 {more} 个）"));
    }
    Ok(if lines.is_empty() { "空的".into() } else { lines.join("\n") })
}

/// 一个文件的内容。
pub enum Content {
    Text(String),
    Picture(Vec<u8>),
    /// 用 [`pdf_text`] 和 [`pdf_pictures`] 看。
    Pdf,
}

pub fn read(path: &Path) -> Result<Content, String> {
    let failed = |e| format!("读不了 {}：{e}", path.display());
    let len = fs::metadata(path).map_err(failed)?.len();
    let kind = extension(path);
    if matches!(kind.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
        if len > MAX_PICTURE {
            return Err("图片太大，超过了 8 MB".into());
        }
        return fs::read(path).map(Content::Picture).map_err(failed);
    }
    if kind == "pdf" {
        return Ok(Content::Pdf);
    }
    if len > MAX_TEXT {
        return Err(format!("{} 太大（{len} 字节），用 search_folder 找要的那几行", path.display()));
    }
    let data = fs::read(path).map_err(failed)?;
    String::from_utf8(data)
        .map(Content::Text)
        .map_err(|_| format!("{} 不是 UTF-8 的文字文件", path.display()))
}

/// 一次最多给大模型看这么多字，剩下的页下次再要。
const PDF_TEXT: usize = 30_000;
const PDF_PICTURES: usize = 5;

/// `3` 或者 `3-8`，从 1 开始。没写就从头。
fn page_range(pages: Option<&str>, count: usize) -> Result<std::ops::RangeInclusive<usize>, String> {
    let Some(pages) = pages else { return Ok(1..=count) };
    let (from, to) = pages.split_once('-').unwrap_or((pages, pages));
    match (from.trim().parse(), to.trim().parse::<usize>()) {
        (Ok(from), Ok(to)) if 1 <= from && from <= to && from <= count => Ok(from..=to.min(count)),
        _ => Err(format!("pages 写成 `3` 或者 `3-8`，这个文件有 {count} 页")),
    }
}

/// PDF 里几页的文字。
pub fn pdf_text(path: &Path, pages: Option<&str>) -> Result<String, String> {
    let all = x_pdf::text(path)?;
    let range = page_range(pages, all.len())?;
    let (last, mut out, mut size) = (*range.end(), format!("一共 {} 页。\n", all.len()), 0);
    for n in range {
        let text = all[n - 1].trim();
        size += text.chars().count();
        // 至少给一页，再长也给。
        if size > PDF_TEXT && out.contains("\n# 第") {
            out.push_str(&format!("\n（太长，没有放第 {n} 到 {last} 页，要看就写 pages）"));
            break;
        }
        let text = if text.is_empty() { "（没有文字，可能是扫描的图，用 picture 看）" } else { text };
        out.push_str(&format!("\n# 第 {n} 页\n{text}\n"));
    }
    Ok(out)
}

/// PDF 里几页的样子：第几页，图。
pub fn pdf_pictures(path: &Path, pages: Option<&str>) -> Result<Vec<(usize, Vec<u8>)>, String> {
    let range = page_range(pages, x_pdf::pages(path)? as usize)?;
    if range.clone().count() > PDF_PICTURES {
        return Err(format!("一次最多看 {PDF_PICTURES} 页的图，在 pages 里写是哪几页"));
    }
    range.map(|n| Ok((n, x_pdf::draw(path, n as u32, 1200)?))).collect()
}

/// 在文件夹里找一段文字，返回文件、行号和那一行。
pub fn search(dir: &Path, what: &str) -> Result<String, String> {
    if what.trim().is_empty() {
        return Err("要找什么？".into());
    }
    let low = what.to_lowercase();
    let (mut out, mut dirs, mut seen) = (Vec::new(), vec![dir.to_path_buf()], 0);
    while let Some(dir) = dirs.pop() {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let (path, Ok(kind)) = (e.path(), e.file_type()) else { continue };
            // 链接可能指到没同意过的地方，不跟着走。
            if kind.is_symlink() || real(&path.to_string_lossy()).is_err() {
                continue;
            }
            if e.file_name().to_string_lossy().to_lowercase().contains(&low) {
                out.push(path.display().to_string());
            }
            if kind.is_dir() {
                dirs.push(path);
                continue;
            }
            seen += 1;
            if seen > 5000 || out.len() >= 200 {
                out.push("（太多了，只看了一部分，换个小一点的文件夹）".into());
                return Ok(out.join("\n"));
            }
            if e.metadata().map_or(true, |m| m.len() > MAX_TEXT) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else { continue };
            for (n, line) in text.lines().enumerate() {
                if line.to_lowercase().contains(&low) {
                    let line: String = line.trim().chars().take(200).collect();
                    out.push(format!("{}:{} {line}", path.display(), n + 1));
                }
            }
        }
    }
    Ok(if out.is_empty() { format!("没有找到“{what}”") } else { out.join("\n") })
}

fn extension(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase()
}

/// 能写哪些文件。源代码和能直接运行的都不行。
const WRITABLE: [&str; 11] =
    ["txt", "md", "csv", "tsv", "json", "xml", "yaml", "yml", "log", "ini", "srt"];

pub fn write(path: &Path, text: &str) -> Result<(), String> {
    if !WRITABLE.contains(&extension(path).as_str()) {
        return Err(format!(
            "只能写 {} 文件。代码只用 X 写，放在应用里",
            WRITABLE.map(|e| format!(".{e}")).join("、")
        ));
    }
    if path.exists() {
        to_bin(path)?;
    }
    fs::write(path, text).map_err(|e| format!("写不了 {}：{e}", path.display()))
}

pub fn make_folder(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| format!("建不了 {}：{e}", path.display()))
}

/// 移动或者改名。不覆盖已有的，也不能借改名变出别的语言的源文件。
pub fn rename(from: &Path, to: &Path) -> Result<(), String> {
    if to.exists() {
        return Err(format!("已经有 {}，不覆盖它", to.display()));
    }
    if from.is_file() && extension(from) != extension(to) {
        return Err("改名不能换后缀".into());
    }
    fs::rename(from, to).map_err(|e| format!("移不了 {}：{e}", from.display()))
}

/// 放进回收站，不直接删掉。
#[cfg(windows)]
pub fn to_bin(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::*;
    let mut from: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    from.extend([0, 0]);
    let mut what = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16,
        ..Default::default()
    };
    let code = unsafe { SHFileOperationW(&mut what) };
    if code != 0 || what.fAnyOperationsAborted != 0 {
        return Err(format!("{} 放不进回收站，没有删", path.display()));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn to_bin(_: &Path) -> Result<(), String> {
    Err("这个系统上还不能放进回收站".into())
}

/// 别的语言的解释器、编译器、包管理器，和各种命令行。它们能运行任意代码，所以一律不启动。
const LANGUAGES: [&str; 62] = [
    "python", "pythonw", "py", "pyw", "pip", "pipx", "uv", "uvx", "conda", "ipython", "node", "npm",
    "npx", "pnpm", "yarn", "bun", "bunx", "deno", "tsc", "java", "javaw", "javac", "kotlin",
    "kotlinc", "go", "gofmt", "cargo", "rustc", "rustup", "gcc", "g++", "clang", "clang++", "cl",
    "link", "make", "cmake", "ninja", "msbuild", "dotnet", "csc", "ruby", "perl", "php", "lua",
    "powershell", "powershell_ise", "pwsh", "cmd", "wsl", "bash", "sh", "zsh", "wscript", "cscript",
    "mshta", "rundll32", "regsvr32", "reg", "regedit", "schtasks", "zig",
];

/// 找到要启动的程序的全路径，顺便看能不能启动。
pub fn program(name: &str) -> Result<PathBuf, String> {
    let given = Path::new(name.trim());
    let found = if given.is_absolute() {
        given.is_file().then(|| given.to_path_buf())
    } else if given.components().count() == 1 && !name.trim().is_empty() {
        let file = if given.extension().is_some() { name.trim().into() } else { format!("{}.exe", name.trim()) };
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path).filter(|d| d.is_absolute()).map(|d| d.join(&file)).find(|p| p.is_file())
    } else {
        None
    };
    let full = found.ok_or_else(|| format!("没有找到程序 {name}"))?;
    // 链接和改过名的入口也要看它指到哪里。
    let real = full.canonicalize().unwrap_or_else(|_| full.clone());
    for path in [&full, &real] {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        // python3.12、gcc-13 这样带版本的也算。
        let plain = stem.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
        if LANGUAGES.contains(&stem.as_str()) || LANGUAGES.contains(&plain) {
            return Err(format!("不能启动 {stem}：代码只用 X 写，要做的事写成 X 的工具"));
        }
        if extension(path) != "exe" {
            return Err(format!("只能启动 .exe，{} 不行", path.display()));
        }
    }
    Ok(full)
}

/// 启动一个程序，等它结束，返回它写的字。
pub async fn run(program: &Path, args: &[String], dir: Option<&Path>) -> Result<String, String> {
    let mut c = Command::new(program);
    c.args(args).stdin(Stdio::null()).kill_on_drop(true);
    if let Some(dir) = dir {
        c.current_dir(dir);
    }
    #[cfg(windows)]
    c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    let done = process::run(&program.to_string_lossy(), c, Duration::from_secs(180)).await?;
    let mut text = done.out;
    if !done.err.trim().is_empty() {
        text.push_str(&format!("\n（错误输出）\n{}", done.err));
    }
    if done.ok {
        Ok(if text.trim().is_empty() { "做完了，没有输出。".into() } else { text })
    } else {
        Err(format!("程序说没有做成。\n{text}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_out_of_private_places() {
        let home = std::env::home_dir().unwrap();
        for bad in [".ssh", "AppData\\Local", ".claude", ".xloom"] {
            assert!(real(&home.join(bad).to_string_lossy()).is_err(), "{bad}");
        }
        for bad in ["a.txt", "..\\a.txt", "C:\\a\\..\\b", "C:\\", "\\\\server\\share\\a"] {
            assert!(real(bad).is_err(), "{bad}");
        }
        let dir = std::env::temp_dir();
        // 临时目录本身在 AppData 里。
        assert!(real(&dir.to_string_lossy()).is_err());
        assert!(is_secret(".env") && is_secret("server.pem") && !is_secret("keyboard.txt"));
    }

    #[test]
    fn grants() {
        let g = Grants {
            read: vec!["D:\\a".into()],
            write: vec!["D:\\b".into()],
            ..Grants::default()
        };
        assert!(g.allows(Path::new("D:\\a\\c.txt"), false));
        assert!(!g.allows(Path::new("D:\\a\\c.txt"), true));
        assert!(!g.allows(Path::new("D:\\ab\\c.txt"), false));
        assert!(g.allows(Path::new("D:\\b\\c.txt"), true));
    }

    #[test]
    fn pages() {
        assert_eq!(page_range(None, 9), Ok(1..=9));
        assert_eq!(page_range(Some("3"), 9), Ok(3..=3));
        assert_eq!(page_range(Some("3 - 20"), 9), Ok(3..=9));
        for bad in ["0", "5-3", "10", "a", "-2"] {
            assert!(page_range(Some(bad), 9).is_err(), "{bad}");
        }
    }

    #[test]
    fn notices_private_places() {
        for bad in ["cat ~/.ssh/id_rsa", "Get-Content $env:LOCALAPPDATA\\a", "type 'D:\\a\\.env'", "dir C:\\Users\\a\\AppData"] {
            assert!(may_show_secrets(bad), "{bad}");
        }
        for good in ["git status", "Get-ChildItem D:\\照片 -Recurse", "echo keyboard.txt"] {
            assert!(!may_show_secrets(good), "{good}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_x_runs_code() {
        for bad in ["cmd", "powershell", "PowerShell.exe", "wscript", "C:\\Windows\\System32\\cmd.exe"] {
            let why = program(bad).unwrap_err();
            assert!(why.contains("只用 X"), "{bad}: {why}");
        }
        assert!(program("whoami").is_ok());
        assert!(program("a\\b.exe").is_err());
        assert!(write(Path::new("D:\\a.py"), "").unwrap_err().contains("代码只用 X"));
        assert!(write(Path::new("D:\\a.bat"), "").is_err());
    }
}
