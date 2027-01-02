//! Minimal reader for the index emitted by std.release.trailer.
//! Use a private, fresh directory. Content hashes detect damage, not provenance.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};
use tempfile::TempDir;

/// Only a fresh, short-lived launch under the installer's control supplies this flag.
/// No user command line argument is reserved and no authority is granted by the flag.
pub const BOOT_CHECK: &str = "X_BUNDLE_BOOT_CHECK";
pub const READY: u8 = 72;
pub fn checking_boot() -> bool {
    std::env::var_os(BOOT_CHECK).as_deref() == Some(std::ffi::OsStr::new("1"))
}

const CHUNK: usize = 1 << 20;
const MAX_SIZE: u64 = 512 << 20;
const MAGIC: &[u8] = b"XLOOMPK1";

#[derive(Deserialize, Serialize, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub path: String,
    pub size: u64,
    pub checks: Vec<String>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, x_ide_text::t!("发行包的文件清单无效。"))
}

fn segment(part: &str) -> bool {
    if part.is_empty()
        || part.len() > 100
        || part.starts_with('.')
        || part.ends_with('.')
        || !part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return false;
    }
    let stem = part.split('.').next().unwrap();
    !matches!(stem, "con" | "prn" | "aux" | "nul")
        && !matches!(
            stem.as_bytes(),
            [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']
        )
}

fn validate(list: &[Member], total: u64) -> io::Result<()> {
    if !(2..=4096).contains(&list.len()) || list[0].size == 0 || total > MAX_SIZE {
        return Err(invalid());
    }
    let mut files = HashSet::new();
    let mut dirs = HashSet::new();
    let mut left = total;
    for member in list {
        left = left.checked_sub(member.size).ok_or_else(invalid)?;
        let path = member.path.to_ascii_lowercase();
        if path.len() > 240
            || !path.split('/').all(segment)
            || dirs.contains(&path)
            || !files.insert(path.clone())
            || member.checks.len() as u64 != member.size.div_ceil(CHUNK as u64)
        {
            return Err(invalid());
        }
        for (end, _) in path.match_indices('/') {
            if files.contains(&path[..end]) {
                return Err(invalid());
            }
            dirs.insert(path[..end].to_owned());
        }
    }
    if left != 0 {
        return Err(invalid());
    }
    Ok(())
}

pub fn embedded(exe: &Path) -> bool {
    let Ok(mut file) = File::open(exe) else {
        return false;
    };
    let mut tail = [0; 8];
    file.seek(SeekFrom::End(-8)).is_ok() && file.read_exact(&mut tail).is_ok() && tail == MAGIC
}

fn index(file: &mut File) -> io::Result<Vec<Member>> {
    let start = file.seek(SeekFrom::End(-24))?;
    let mut tail = [0; 24];
    file.read_exact(&mut tail)?;
    if &tail[16..] != MAGIC {
        return Err(invalid());
    }
    let i = tail[..16]
        .iter()
        .rposition(|&c| c == b'\n')
        .ok_or_else(invalid)?;
    let digits = &tail[i + 1..16];
    if digits.first() == Some(&b'0') || !digits.iter().all(u8::is_ascii_digit) {
        return Err(invalid());
    }
    let len: usize = std::str::from_utf8(digits)
        .ok()
        .and_then(|n| n.parse().ok())
        .filter(|&n| (1..=CHUNK).contains(&n))
        .ok_or_else(invalid)?;
    let offset = (start + i as u64)
        .checked_sub(len as u64)
        .ok_or_else(invalid)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = vec![0; len];
    file.read_exact(&mut bytes)?;
    let list = serde_json::from_slice::<Vec<Member>>(&bytes)?;
    validate(&list, offset)?;
    file.rewind()?;
    Ok(list)
}

fn checksum(bytes: &[u8]) -> io::Result<String> {
    let digest = x_runtime::release::digest(bytes).map_err(io::Error::other)?;
    Ok(digest.iter().map(|v| format!("{v:02x}")).collect())
}

/// Stream a bounded source into a staged product. No paths are taken from an index here.
pub fn append(
    path: &str,
    mut src: impl Read,
    size: u64,
    out: &mut File,
    remaining: &mut u64,
) -> io::Result<Member> {
    *remaining = (*remaining)
        .min(MAX_SIZE)
        .checked_sub(size)
        .ok_or_else(invalid)?;
    let mut bytes = vec![0; CHUNK];
    let mut checks = Vec::new();
    let mut left = size;
    while left != 0 {
        let block = &mut bytes[..left.min(CHUNK as u64) as usize];
        src.read_exact(block)?;
        checks.push(checksum(block)?);
        out.write_all(block)?;
        left -= block.len() as u64;
    }
    if src.read(&mut bytes[..1])? != 0 {
        return Err(io::Error::other(x_ide_text::t!("构建期间内容长度已变更：{1}", path)));
    }
    Ok(Member {
        path: path.into(),
        size,
        checks,
    })
}

fn copy_checked(
    file: &mut File,
    item: &Member,
    buffer: &mut [u8],
    mut out: impl Write,
) -> io::Result<()> {
    let mut left = item.size;
    for expected in &item.checks {
        let block = &mut buffer[..left.min(CHUNK as u64) as usize];
        file.read_exact(block)?;
        if &checksum(block)? != expected {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                x_ide_text::t!("发行文件校验失败：{1}", item.path),
            ));
        }
        out.write_all(block)?;
        left -= block.len() as u64;
    }
    Ok(())
}

/// Recheck the exact staged file before publishing. Never execute it here.
pub fn verify(file: &mut File, expected: &[Member]) -> io::Result<()> {
    if index(file)? != expected {
        return Err(invalid());
    }
    let mut buffer = vec![0; CHUNK];
    for item in expected {
        copy_checked(file, item, &mut buffer, io::sink())?;
    }
    Ok(())
}

/// Extract only after checking the whole tree. On error the private scratch tree drops.
pub fn unpack(exe: &Path, parent: &Path, template: &str) -> io::Result<TempDir> {
    extract(exe, parent, template, None)
}

/// Read one bounded member without unpacking. The whole index is validated first.
pub fn member(exe: &Path, name: &str, limit: u64) -> io::Result<Vec<u8>> {
    let mut file = File::open(exe)?;
    let list = index(&mut file)?;
    let mut offset = 0;
    for item in &list {
        if item.path == name {
            if item.size > limit {
                return Err(invalid());
            }
            file.seek(SeekFrom::Start(offset))?;
            let mut bytes = Vec::with_capacity(item.size as usize);
            copy_checked(&mut file, item, &mut vec![0; CHUNK], &mut bytes)?;
            return Ok(bytes);
        }
        offset += item.size;
    }
    Err(io::ErrorKind::NotFound.into())
}

/// Verify the template without copying it. Require exactly the named payload in order.
pub fn payload(exe: &Path, parent: &Path, template: &str, names: &[&str]) -> io::Result<TempDir> {
    extract(exe, parent, template, Some(names))
}

fn extract(
    exe: &Path,
    parent: &Path,
    template: &str,
    names: Option<&[&str]>,
) -> io::Result<TempDir> {
    let mut file = File::open(exe)?;
    let list = index(&mut file)?;
    if list[0].path != template {
        return Err(invalid());
    }
    let dir = tempfile::Builder::new()
        .prefix("package-")
        .tempdir_in(parent)?;
    let mut buffer = vec![0; CHUNK];
    let mut members = list.iter();
    if let Some(expected) = names {
        if !list[1..]
            .iter()
            .map(|m| m.path.as_str())
            .eq(expected.iter().copied())
        {
            return Err(invalid());
        }
        copy_checked(
            &mut file,
            members.next().ok_or_else(invalid)?,
            &mut buffer,
            io::sink(),
        )?;
    }
    for member in members {
        let name = dir.path().join(&member.path);
        fs::create_dir_all(name.parent().ok_or_else(invalid)?)?;
        copy_checked(&mut file, member, &mut buffer, File::create_new(name)?)?;
    }
    Ok(dir)
}
