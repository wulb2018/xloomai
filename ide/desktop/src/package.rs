//! Bootstrap a single-file executable before xhost is available. The X program
//! selects all members and writes the index. Never unpack over installed files.
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};
use tempfile::TempDir;

#[derive(Deserialize)]
struct Member {
    path: String,
    size: u64,
}

const MAGIC: &[u8] = b"XLOOMPK1";
const INVALID: &str = "发行包的文件清单无效。";

pub fn embedded(exe: &Path) -> bool {
    let Ok(mut file) = File::open(exe) else {
        return false;
    };
    let mut tail = [0; 8];
    file.seek(SeekFrom::End(-8)).is_ok() && file.read_exact(&mut tail).is_ok() && tail == MAGIC
}

pub fn unpack(exe: &Path, parent: &Path) -> io::Result<TempDir> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, INVALID);
    let mut file = File::open(exe)?;
    let start = file.seek(SeekFrom::End(-24))?;
    let mut tail = [0; 16];
    file.read_exact(&mut tail)?;
    let i = tail.iter().rposition(|&c| c == b'\n').ok_or_else(invalid)?;
    let len: usize = std::str::from_utf8(&tail[i + 1..])
        .ok()
        .and_then(|n| n.parse().ok())
        .filter(|&n| (1..=1048576).contains(&n))
        .ok_or_else(invalid)?;
    let offset = (start + i as u64)
        .checked_sub(len as u64)
        .ok_or_else(invalid)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = vec![0; len];
    file.read_exact(&mut bytes)?;
    let list: Vec<Member> = serde_json::from_slice(&bytes)?;
    if list.is_empty() || list.iter().try_fold(0u64, |n, m| n.checked_add(m.size)) != Some(offset) {
        return Err(invalid());
    }
    let dir = tempfile::Builder::new()
        .prefix("package-")
        .tempdir_in(parent)?;
    file.rewind()?;
    for member in list {
        if !member.path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        }) {
            return Err(invalid());
        }
        let name = dir.path().join(member.path);
        fs::create_dir_all(name.parent().ok_or_else(invalid)?)?;
        let mut out = File::create_new(name)?;
        if io::copy(&mut (&mut file).take(member.size), &mut out)? != member.size {
            return Err(invalid());
        }
    }
    Ok(dir)
}
