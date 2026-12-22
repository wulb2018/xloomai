//! `file://` 地址和本机路径的转换。

use std::path::{Path, PathBuf};

/// 路径；不是 `file:` 地址（例如没有保存过的新文件）时为 `None`。
pub fn to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let (host, path) = match rest.find('/') {
        Some(0) => ("", rest),
        Some(k) => rest.split_at(k),
        None => return None,
    };
    let path = decode(path)?;
    if !cfg!(windows) {
        return Some(PathBuf::from(path));
    }
    if !host.is_empty() && host != "localhost" {
        return Some(PathBuf::from(format!(r"\\{host}{}", path.replace('/', r"\"))));
    }
    // `/e:/a/b` → `E:\a\b`。盘符统一写成大写：编辑器给的多半是小写，和别处得到的路径对不上。
    let p = path.trim_start_matches('/');
    let mut cs = p.chars();
    match (cs.next(), cs.next()) {
        (Some(d), Some(':')) if d.is_ascii_alphabetic() => Some(PathBuf::from(format!("{}:{}", d.to_ascii_uppercase(), cs.as_str().replace('/', r"\")))),
        _ => Some(PathBuf::from(p.replace('/', r"\"))),
    }
}

/// 路径 → 地址。写法和 VS Code 相同（盘符小写，冒号转义），免得同一个文件被当成两个。
pub fn from_path(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//") {
        return format!("file://{}", encode(rest));
    }
    let s = match s.as_bytes() {
        [d, b':', ..] if cfg!(windows) => format!("/{}{}", d.to_ascii_lowercase() as char, &s[1..]),
        _ => s,
    };
    format!("file://{}", encode(&s))
}

fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn windows_paths() {
        let p = to_path("file:///e%3A/AI%20Projects/%E6%95%B0/a.x").unwrap();
        assert_eq!(p, PathBuf::from(r"E:\AI Projects\数\a.x"));
        assert_eq!(from_path(&p), "file:///e%3A/AI%20Projects/%E6%95%B0/a.x");
        assert_eq!(to_path("file:///E:/a.x").unwrap(), PathBuf::from(r"E:\a.x"));
        assert_eq!(to_path("untitled:Untitled-1"), None);
    }

    #[test]
    #[cfg(not(windows))]
    fn unix_paths() {
        let p = to_path("file:///home/a%20b/%E6%95%B0.x").unwrap();
        assert_eq!(p, PathBuf::from("/home/a b/数.x"));
        assert_eq!(from_path(&p), "file:///home/a%20b/%E6%95%B0.x");
    }
}
