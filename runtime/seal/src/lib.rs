//! # 程序文件的格式
//!
//! 数字都是小端。
//!
//! ```text
//! 0            原样的 xhost
//!              补 0，到 16 的倍数
//! start        内容：各镜像、各工具说明，一个接一个，每个前面补 0 到 16 的倍数
//!              清单：UTF-8 的 JSON
//!              补 0，使尾部的位置是 8 的倍数
//! end-64       尾部，64 字节
//! end
//! ```
//!
//! 尾部：
//!
//! | 位置 | 大小 | 内容 |
//! |---|---|---|
//! | 0 | 8 | `start`，从文件开头算 |
//! | 8 | 8 | `size`：从 `start` 到尾部以前，一共多少字节，包括补的 0 |
//! | 16 | 8 | `list_at`：清单从 `start` 算起的位置 |
//! | 24 | 4 | `list_size`：清单多少字节 |
//! | 28 | 4 | 格式版本，现在是 1 |
//! | 32 | 24 | `start` 起 `size` 个字节的 SHA-256 的**前 24 字节** |
//! | 56 | 8 | `XLOOMEXE` |
//!
//! 清单：
//!
//! ```json
//! {
//!   "name": "pick",
//!   "x": "0.1.0-beta.2",
//!   "options": ["--allow-read", "pick.Main.files={exe}/data", "--allow-console", "pick.Main.io"],
//!   "start": {"image": 0, "tool": "main"},
//!   "images": [
//!     {"unit": "pick.Main", "at": 0, "size": 53248, "tools_at": 53248, "tools_size": 912}
//!   ]
//! }
//! ```
//!
//! - `at`、`tools_at` 从 `start` 算起。没有工具说明时 `tools_size` 是 0。
//! - `options` 是原样的宿主选项，一个选项名后面一个值。
//! - `start.image` 从 0 起，对着 `images` 的次序。织入也照这个次序。
//! - 多出来的字段不理会。以后加字段不用改版本号，改了意思才改。

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::{fs::OpenOptions, path::PathBuf};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(not(windows))]
#[path = "linux.rs"]
mod system;

const MARK: &[u8; 8] = b"XLOOMEXE";
const LIMIT: usize = 1 << 30;
pub const OPTIONS: &[&str] = &[
    "--allow-net",
    "--allow-key",
    "--allow-read",
    "--allow-write",
    "--allow-program",
    "--allow-console",
    "--allow-env",
    "--key-group",
    "--listen",
    "--state",
    "--wait-ms",
    "--stack",
    "--memory",
];

/// 把 --stack、--memory 的值换成字节。只接受十进制数字加一个小写单位。
pub fn size(option: &str, value: &str) -> Result<usize, String> {
    let parse = || {
        let (unit, digits) = value.as_bytes().split_last()?;
        let factor = match unit {
            b'k' => 1 << 10,
            b'm' => 1 << 20,
            b'g' => 1 << 30,
            _ => return None,
        };
        if !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let n = std::str::from_utf8(digits).ok()?.parse::<usize>().ok()?;
        n.checked_mul(factor)
    };
    let bytes = parse().filter(|&n| n >= 1 << 20);
    match option {
        "--stack" => bytes
            .filter(|&n| n <= 1 << 30)
            .ok_or_else(|| "--stack needs a size from 1m to 1g, such as 64m".into()),
        "--memory" => {
            bytes.ok_or_else(|| "--memory needs a size of at least 1m, such as 512m".into())
        }
        _ => Err(format!("unknown option `{option}`")),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Image {
    pub unit: String,
    pub image: Vec<u8>,
    pub tools: Option<Vec<u8>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    pub x: String,
    pub options: Vec<String>,
    /// 第几个镜像，从 0 起；哪个工具。
    pub start: (usize, String),
    pub images: Vec<Image>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    Checksum,
    End,
    List(String),
    Newer,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Checksum => f.write_str("the checksum does not match"),
            Self::End => f.write_str("its end record is not valid"),
            Self::List(reason) => write!(f, "its list cannot be read: {reason}"),
            Self::Newer => f.write_str("it was made by a newer version of X"),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct List {
    name: String,
    x: String,
    options: Vec<String>,
    start: Start,
    images: Vec<Part>,
}
#[derive(Serialize, Deserialize)]
struct Start {
    image: usize,
    tool: String,
}
#[derive(Serialize, Deserialize)]
struct Part {
    unit: String,
    at: usize,
    size: usize,
    tools_at: usize,
    tools_size: usize,
}

impl List {
    fn check(&self) -> Result<(), String> {
        // {data} 只在用户数据目录下加一级包名。
        if self.name.is_empty()
            || matches!(self.name.as_str(), "." | "..")
            || self.name.contains(['/', '\\', ':', '\0'])
        {
            return Err("invalid program name".into());
        }
        if self.start.image >= self.images.len() {
            return Err("the starting image is missing".into());
        }
        if self.options.len() % 2 != 0 {
            return Err("an option has no value".into());
        }
        for pair in self.options.chunks_exact(2) {
            if !OPTIONS.contains(&pair[0].as_str()) {
                return Err(format!("unknown option `{}`", pair[0]));
            }
            if matches!(pair[0].as_str(), "--stack" | "--memory") {
                size(&pair[0], &pair[1])?;
            }
        }
        Ok(())
    }
}

fn get<const N: usize>(file: &mut File, at: u64) -> io::Result<[u8; N]> {
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = [0; N];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

// PE 的证书表项给的是文件偏移。返回证书起点和可选头起点，后者只在写新副本时用。
fn certificate(file: &mut File, len: u64) -> Option<(u64, u64)> {
    if get::<2>(file, 0).ok()? != *b"MZ" {
        return None;
    }
    let pe = u64::from(u32::from_le_bytes(get(file, 0x3c).ok()?));
    if get::<4>(file, pe).ok()? != *b"PE\0\0" {
        return None;
    }
    let base = pe.checked_add(24)?;
    let header = get::<152>(file, base).ok()?;
    if u16::from_le_bytes(header[..2].try_into().ok()?) != 0x20b
        || u32::from_le_bytes(header[108..112].try_into().ok()?) < 5
    {
        return None;
    }
    let at = u64::from(u32::from_le_bytes(header[144..148].try_into().ok()?));
    (at != 0 && at <= len).then_some((at, base))
}

fn tail(file: &mut File, end: u64) -> Option<[u8; 64]> {
    let record = get::<64>(file, end.checked_sub(64)?).ok()?;
    (&record[56..] == MARK).then_some(record)
}

/// 尚未看到标记时按普通宿主处理。看到后，任何错误都不能回退到宿主命令行。
pub fn read(file: &mut File) -> Result<Option<Program>, Fault> {
    use Fault::End;
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return Ok(None);
    };
    let end = certificate(file, len).map_or(len, |p| p.0);
    let Some(record) = tail(file, end) else {
        return Ok(None);
    };
    match u32::from_le_bytes(record[28..32].try_into().unwrap()) {
        1 => {}
        0 => return Err(End),
        _ => return Err(Fault::Newer),
    }
    let start = u64::from_le_bytes(record[..8].try_into().unwrap());
    let size = u64::from_le_bytes(record[8..16].try_into().unwrap());
    if start % 16 != 0
        || size > LIMIT as u64
        || start.checked_add(size).and_then(|v| v.checked_add(64)) != Some(end)
    {
        return Err(End);
    }
    let at =
        usize::try_from(u64::from_le_bytes(record[16..24].try_into().unwrap())).map_err(|_| End)?;
    let n = u32::from_le_bytes(record[24..28].try_into().unwrap()) as usize;
    let last = at
        .checked_add(n)
        .filter(|&v| v <= size as usize)
        .ok_or(End)?;
    file.seek(SeekFrom::Start(start)).map_err(|_| End)?;
    let mut bytes = vec![0; size as usize];
    file.read_exact(&mut bytes).map_err(|_| End)?;
    if x_native::hash_sha256(&bytes)[..24] != record[32..56] {
        return Err(Fault::Checksum);
    }
    let list: List =
        serde_json::from_slice(&bytes[at..last]).map_err(|e| Fault::List(e.to_string()))?;
    list.check().map_err(Fault::List)?;
    let mut images = Vec::new();
    // 依次切出清单以前的各段，不让一份内容被重复分配。
    let mut next = 0;
    let mut take = |pos: usize, count: usize| -> Result<Vec<u8>, Fault> {
        if pos % 16 != 0 || pos < next {
            return Err(End);
        }
        next = pos.checked_add(count).filter(|&v| v <= at).ok_or(End)?;
        Ok(bytes[pos..next].to_vec())
    };
    for part in list.images {
        let image = take(part.at, part.size)?;
        let tools = if part.tools_size == 0 {
            if part.tools_at > size as usize {
                return Err(End);
            }
            None
        } else {
            Some(take(part.tools_at, part.tools_size)?)
        };
        images.push(Image {
            unit: part.unit,
            image,
            tools,
        });
    }
    Ok(Some(Program {
        name: list.name,
        x: list.x,
        options: list.options,
        start: (list.start.image, list.start.tool),
        images,
    }))
}

pub fn own() -> Result<Option<Program>, Fault> {
    match system::own_image() {
        Ok(mut file) => read(&mut file),
        Err(_) => Ok(None),
    }
}

#[cfg(windows)]
fn temporary(to: &Path, options: &OpenOptions) -> io::Result<(File, PathBuf)> {
    for n in 0..128 {
        let path = to.with_file_name(format!(".x-seal-{}-{n}", std::process::id()));
        if path == to {
            continue;
        }
        match options.open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "cannot create a temporary program file",
    ))
}

fn align(value: usize, unit: usize) -> io::Result<usize> {
    value
        .checked_add(unit - 1)
        .map(|v| v & !(unit - 1))
        .filter(|&v| v <= LIMIT)
        .ok_or_else(|| io::Error::other("the program contents exceed 1 GiB"))
}

fn append(bytes: &mut Vec<u8>, data: &[u8], unit: usize) -> io::Result<usize> {
    let at = align(bytes.len(), unit)?;
    if data.len() > LIMIT - at {
        return Err(io::Error::other("the program contents exceed 1 GiB"));
    }
    bytes.resize(at, 0);
    bytes.extend_from_slice(data);
    Ok(at)
}

fn assemble(host: &Path, p: &Program, out: &mut File) -> io::Result<u64> {
    let mut file = File::open(host)?;
    let len = file.metadata()?.len();
    let cert = certificate(&mut file, len);
    let end = cert.map_or(len, |p| p.0);
    if tail(&mut file, end).is_some() {
        return Err(io::Error::other("this host already contains a program"));
    }
    file.rewind()?;
    if io::copy(&mut file.take(end), out)? != end {
        return Err(io::Error::other("the host file was cut short"));
    }
    if let Some((_, base)) = cert {
        // 更改内容后旧签名已无效。只清除副本中的校验和和证书表项。
        for (offset, n) in [(64, 4), (144, 8)] {
            let at = base
                .checked_add(offset)
                .filter(|&v| v.checked_add(n).is_some_and(|last| last <= end))
                .ok_or_else(|| io::Error::other("invalid certificate table"))?;
            out.seek(SeekFrom::Start(at))?;
            out.write_all(&[0; 8][..n as usize])?;
        }
        out.seek(SeekFrom::Start(end))?;
    }
    let pad = (16 - end % 16) % 16;
    out.write_all(&[0; 16][..pad as usize])?;
    let start = end
        .checked_add(pad)
        .ok_or_else(|| io::Error::other("the host file is too large"))?;
    let mut bytes = Vec::new();
    let mut images = Vec::new();
    for i in &p.images {
        let at = append(&mut bytes, &i.image, 16)?;
        let (tools_at, tools_size) = match &i.tools {
            None => (0, 0),
            Some(tools) => (append(&mut bytes, tools, 16)?, tools.len()),
        };
        images.push(Part {
            unit: i.unit.clone(),
            at,
            size: i.image.len(),
            tools_at,
            tools_size,
        });
    }
    let list = List {
        name: p.name.clone(),
        x: p.x.clone(),
        options: p.options.clone(),
        start: Start {
            image: p.start.0,
            tool: p.start.1.clone(),
        },
        images,
    };
    list.check().map_err(io::Error::other)?;
    let json = serde_json::to_vec(&list)?;
    let list_at = append(&mut bytes, &json, 1)?;
    let size = align(bytes.len(), 8)?;
    bytes.resize(size, 0);
    out.write_all(&bytes)?;
    out.write_all(&start.to_le_bytes())?;
    out.write_all(&(size as u64).to_le_bytes())?;
    out.write_all(&(list_at as u64).to_le_bytes())?;
    out.write_all(&(json.len() as u32).to_le_bytes())?;
    out.write_all(&1u32.to_le_bytes())?;
    out.write_all(&x_native::hash_sha256(&bytes)[..24])?;
    out.write_all(MARK)?;
    out.stream_position()
}

/// 先在同一目录写入并回读，确认无误后再替换目标。
pub fn write(host: &Path, program: &Program, to: &Path) -> Result<u64, String> {
    let (mut out, path) = system::stage(to).map_err(|e| e.to_string())?;
    let result = assemble(host, program, &mut out)
        .map_err(|e| e.to_string())
        .and_then(|size| {
            if read(&mut out).map_err(|e| e.to_string())?.as_ref() != Some(program) {
                return Err("the new program file does not match the original".into());
            }
            Ok(size)
        });
    drop(out);
    match result {
        Ok(size) => system::publish(&path, to)
            .map(|()| size)
            .map_err(|e| e.to_string()),
        Err(e) => {
            let _ = fs::remove_file(path);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_need_a_whole_number_and_lowercase_unit() {
        for bad in [
            "",
            "k",
            "0g",
            "1",
            "1M",
            "-1m",
            "+1m",
            " 1m",
            "1m ",
            "1.0m",
            "1023k",
            "18446744073709551615g",
        ] {
            assert!(size("--stack", bad).is_err());
            assert!(size("--memory", bad).is_err());
        }
        assert_eq!(size("--stack", "1024k").unwrap(), 1 << 20);
        assert_eq!(size("--stack", "1g").unwrap(), 1 << 30);
        assert!(size("--stack", "1025m").is_err());
        assert_eq!(size("--memory", "2g").unwrap(), 2 << 30);
    }

    #[test]
    fn round_trip_and_end_record() {
        let dir = std::env::temp_dir().join(format!("x-seal-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let host = dir.join("host");
        let app = dir.join("app");
        let other = dir.join("other");
        let p = Program {
            name: "pick".into(),
            x: "0.1".into(),
            options: vec!["--allow-console".into(), "main.term".into()],
            start: (1, "main".into()),
            images: vec![
                Image {
                    unit: "one".into(),
                    image: vec![1, 2, 3],
                    tools: None,
                },
                Image {
                    unit: "two".into(),
                    image: vec![4, 5],
                    tools: Some(b"{}".to_vec()),
                },
            ],
        };
        let load = || read(&mut File::open(&app).unwrap());
        fs::write(&host, b"\x7fELF").unwrap();
        let size = write(&host, &p, &app).unwrap();
        assert_eq!(load().unwrap().as_ref(), Some(&p));
        let original = fs::read(&app).unwrap();
        assert_eq!(size as usize, original.len());
        assert_eq!(size % 8, 0);
        let tail = original.len() - 64;
        for field in [0, 8, 16, 24, 28, 32, 56] {
            let mut bytes = original.clone();
            bytes[tail + field] ^= 1;
            fs::write(&app, &bytes).unwrap();
            if field == 56 {
                assert_eq!(load(), Ok(None));
            } else {
                assert!(load().is_err(), "{field}");
            }
        }
        fs::write(&app, &original[..original.len() - 1]).unwrap();
        assert_eq!(load(), Ok(None));

        // 模拟先拼装再签名，以及用已签名的宿主拼装。
        let mut pe = vec![0; 512];
        pe[..2].copy_from_slice(b"MZ");
        pe[60] = 128;
        pe[128..132].copy_from_slice(b"PE\0\0");
        let header = 152;
        pe[header..header + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        pe[header + 108] = 5;
        fs::write(&host, &pe).unwrap();
        let size = write(&host, &p, &app).unwrap();
        let mut signed = fs::read(&app).unwrap();
        let entry = header + 144;
        signed[entry..entry + 4].copy_from_slice(&(size as u32).to_le_bytes());
        signed[entry + 4] = 16;
        signed.extend_from_slice(&[1; 16]);
        fs::write(&app, &signed).unwrap();
        assert_eq!(load().unwrap().as_ref(), Some(&p));
        pe[header + 64] = 30;
        pe[entry..entry + 4].copy_from_slice(&512u32.to_le_bytes());
        pe[entry + 4] = 16;
        pe.extend_from_slice(&[1; 16]);
        fs::write(&host, &pe).unwrap();
        assert_eq!(write(&host, &p, &app).unwrap(), size);
        let plain = fs::read(&app).unwrap();
        assert_eq!(&plain[entry..entry + 8], &[0; 8]);
        assert_eq!(&plain[header + 64..header + 68], &[0; 4]);
        assert_eq!(fs::read(&host).unwrap(), pe);
        fs::write(&other, b"old").unwrap();
        assert!(write(&app, &p, &other).is_err());
        let mut bad = p;
        bad.options[0] = "--control".into();
        assert!(write(&host, &bad, &other).is_err());
        assert_eq!(fs::read(&other).unwrap(), b"old");
        for path in [host, app, other] {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }
}
