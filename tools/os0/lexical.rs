//! Synthetic inputs only. Never resolve a path or inspect the process environment.
#![forbid(unsafe_code)]

use std::env::{join_paths, split_paths};
use std::ffi::{OsStr, OsString};
use std::fmt::Write;
use std::path::{Component, Path, Prefix};

#[cfg(windows)]
mod native {
    use super::*;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    pub type Unit = u16;
    pub const INVALID: [Unit; 2] = [0xd800, 0xd801];
    pub const BASE: &str = r"C:\base";
    pub const KIND: &str = "u16";
    pub fn from(units: &[Unit]) -> OsString {
        OsString::from_wide(units)
    }
    pub fn units(s: &OsStr) -> Vec<Unit> {
        s.encode_wide().collect()
    }
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    pub type Unit = u8;
    pub const INVALID: [Unit; 2] = [0x80, 0x81];
    pub const BASE: &str = "/base";
    pub const KIND: &str = "u8";
    pub fn from(units: &[Unit]) -> OsString {
        OsString::from_vec(units.to_vec())
    }
    pub fn units(s: &OsStr) -> Vec<Unit> {
        s.as_bytes().to_vec()
    }
}

// Emit valid JSON strings including embedded NUL. Never format arbitrary OS units as UTF-8.
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0}'..='\u{1f}' => write!(&mut out, "\\u{:04x}", ch as u32).unwrap(),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn text(s: &OsStr) -> String {
    quoted(s.to_str().expect("synthetic Unicode path"))
}

fn optional(s: Option<&OsStr>) -> String {
    s.map_or_else(|| "null".into(), text)
}

fn array(values: impl Iterator<Item = String>) -> String {
    format!("[{}]", values.collect::<Vec<_>>().join(","))
}

fn component(c: Component<'_>) -> String {
    let kind = match c {
        Component::Prefix(p) => match p.kind() {
            Prefix::Disk(_) => "Disk",
            Prefix::UNC(..) => "UNC",
            Prefix::DeviceNS(_) => "DeviceNS",
            Prefix::Verbatim(_) => "Verbatim",
            Prefix::VerbatimDisk(_) => "VerbatimDisk",
            Prefix::VerbatimUNC(..) => "VerbatimUNC",
        },
        Component::RootDir => "RootDir",
        Component::CurDir => "CurDir",
        Component::ParentDir => "ParentDir",
        Component::Normal(_) => "Normal",
    };
    format!("[{},{}]", quoted(kind), text(c.as_os_str()))
}

fn lexical((id, input, prefix): &(&str, &str, &str)) -> String {
    let p = Path::new(input);
    let stripped = p.strip_prefix(prefix).ok();
    format!(
        concat!(
            r#"{{"id":{},"input":{},"components":{},"absolute":{},"root":{},"parent":{},"#,
            r#""name":{},"stem":{},"extension":{},"base_join_input":{},"input_join_tail":{},"#,
            r#""prefix":{},"stripped":{}}}"#
        ),
        quoted(id),
        quoted(input),
        array(p.components().map(component)),
        p.is_absolute(),
        p.has_root(),
        optional(p.parent().map(Path::as_os_str)),
        optional(p.file_name()),
        optional(p.file_stem()),
        optional(p.extension()),
        text(Path::new(native::BASE).join(p).as_os_str()),
        text(p.join("tail").as_os_str()),
        quoted(prefix),
        optional(stripped.map(Path::as_os_str))
    )
}

fn raw_case(id: &str, input: &[native::Unit]) -> String {
    let s = native::from(input);
    let output = native::units(&s);
    let path = Path::new(&s);
    let joined = join_paths([s.as_os_str()]).unwrap();
    let split = split_paths(&joined)
        .map(|p| native::units(p.as_os_str()))
        .collect::<Vec<_>>();
    format!(
        concat!(
            r#"{{"id":{},"input":{:?},"output":{:?},"equal":{},"valid_text":{},"#,
            r#""lossy":{},"contains_zero":{},"name_units":{:?},"list_split_units":{:?}}}"#
        ),
        quoted(id),
        input,
        output,
        input == output,
        s.to_str().is_some(),
        quoted(&s.to_string_lossy()),
        input.contains(&0),
        native::units(path.file_name().unwrap()),
        split
    )
}

fn list((id, items): &(&str, &[&str])) -> String {
    let input = array(items.iter().map(|s| quoted(s)));
    let result = match join_paths(*items) {
        Ok(value) => {
            let paths = array(split_paths(&value).map(|p| text(p.as_os_str())));
            format!(
                r#""status":"ok","joined":{},"split":{}"#,
                text(&value),
                paths
            )
        }
        Err(_) => String::from(r#""status":"rejected","joined":null,"split":null"#),
    };
    format!(r#"{{"id":{},"items":{},{} }}"#, quoted(id), input, result)
}

fn main() {
    let paths = [
        ("empty", "", ""),
        ("dot", ".", "."),
        ("dotdot", "..", "."),
        ("current", "./a/./b", "./a"),
        ("parent", "a/../b", "a"),
        ("repeated", "a//b///c", "a/b"),
        ("root", "/", "/"),
        ("drive_relative", r"C:dir\item", "C:"),
        ("drive_absolute", r"C:\dir\item", r"C:\dir"),
        ("root_no_drive", r"\dir\item", r"\"),
        (
            "unc",
            r"\\host.invalid\share\dir\item",
            r"\\host.invalid\share",
        ),
        ("verbatim", r"\\?\C:\dir\..\item", r"\\?\C:\dir"),
        (
            "verbatim_unc",
            r"\\?\UNC\host.invalid\share\item",
            r"\\?\UNC\host.invalid\share",
        ),
        ("trailing", "a/b/", "a"),
        ("backslash", r"a\b", "a"),
        ("dotfile", ".profile", "."),
        ("many_dots", "a/archive.tar.gz", "a"),
        ("trailing_dot", "a/file.", "a"),
        ("ordinary", "dir/report.txt", "dir"),
        ("reserved", "dir/CON", "dir"),
        ("reserved_ext", "dir/NUL.txt", "dir"),
        ("segment_boundary", "alpha/item", "al"),
        ("unicode", "目录/🌲.txt", "目录"),
    ];
    let lists: &[(&str, &[&str])] = &[
        ("none", &[]),
        ("empty", &[""]),
        ("gaps", &["", "a", "", "b", ""]),
        ("colon", &["a:b", "c"]),
        ("semicolon", &["a;b", "c"]),
        ("quote", &["a\"b", "c"]),
        ("drive", &[r"C:\dir", r"D:\dir"]),
        ("zero", &["a\0b", "c"]),
    ];
    let [a, b] = native::INVALID;
    let first = native::from(&[65, a, 66]);
    let second = native::from(&[65, b, 66]);
    let unicode = native::units(OsStr::new("树🌲"));
    let raw = [
        raw_case("invalid_a", &[65, a, 66]),
        raw_case("invalid_b", &[65, b, 66]),
        raw_case("zero", &[65, 0, 66]),
        raw_case("unicode", &unicode),
    ];
    let collision = first != second && first.to_string_lossy() == second.to_string_lossy();
    println!(
        concat!(
            r#"{{"base":{},"paths":{},"unit":{},"raw":[{}],"lossy_collision":{},"#,
            r#""lists":{} }}"#
        ),
        quoted(native::BASE),
        array(paths.iter().map(lexical)),
        quoted(native::KIND),
        raw.join(","),
        collision,
        array(lists.iter().map(list))
    );
}
