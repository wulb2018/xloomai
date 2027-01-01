//! 只读检查同目录工具的目标头，不启动或加载候选文件。
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::ExitCode;

fn target() -> Option<&'static str> {
    if cfg!(all(
        target_arch = "x86_64",
        target_os = "windows",
        target_env = "msvc"
    )) {
        Some("x86_64-pc-windows-msvc")
    } else if cfg!(all(
        target_arch = "x86_64",
        target_os = "linux",
        target_env = "gnu"
    )) {
        Some("x86_64-unknown-linux-gnu")
    } else {
        None
    }
}

fn header(mut f: File) -> std::io::Result<bool> {
    let mut h = [0; 64];
    f.read_exact(&mut h)?;
    if cfg!(windows) {
        if &h[..2] != b"MZ" {
            return Ok(false);
        }
        let off = u32::from_le_bytes(h[60..].try_into().unwrap());
        if off < 64 {
            return Ok(false);
        }
        f.seek(SeekFrom::Start(off.into()))?;
        let mut p = [0; 26];
        f.read_exact(&mut p)?;
        // PE32+ AMD64，至少一节，标为可执行且不为 DLL。
        Ok(&p[..6] == b"PE\0\0\x64\x86"
            && p[6..8] != [0, 0]
            && u16::from_le_bytes([p[20], p[21]]) >= 112
            && p[22] & 2 != 0
            && p[23] & 0x20 == 0
            && p[24..] == [11, 2])
    } else {
        // ELF64 小端，允许 PIE。仅看目标头，无法据此排除所有共享库。
        Ok(&h[..7] == b"\x7fELF\x02\x01\x01"
            && matches!(h[16], 2 | 3)
            && h[17..24] == [0, 62, 0, 1, 0, 0, 0]
            && h[52..54] == [64, 0])
    }
}

fn inspect(dir: &Path, tool: &str) -> &'static str {
    let path = dir.join(format!("{tool}{}", std::env::consts::EXE_SUFFIX));
    let metadata = match path.metadata() {
        Ok(m) if m.is_file() => m,
        Ok(_) => return "not_file",
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return "missing",
        Err(_) => return "unreadable",
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return "no_execute_bit";
        }
    }
    if metadata.len() < 64 {
        return "truncated";
    }
    match File::open(path).and_then(header) {
        Ok(true) => "header_match",
        Ok(false) => "header_mismatch",
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => "truncated",
        Err(_) => "unreadable",
    }
}

pub fn run(args: &[String]) -> ExitCode {
    if !args.is_empty() && args != ["--json"] {
        eprintln!("usage: x doctor [--json]");
        return ExitCode::from(2);
    }
    let exe = std::env::current_exe();
    let check = |name| match (target(), exe.as_deref().ok().and_then(Path::parent)) {
        (None, _) => "unsupported_target",
        (_, None) => "unknown_directory",
        (_, Some(dir)) => inspect(dir, name),
    };
    let host = check("xhost");
    let test = check("xtest");
    if args.is_empty() {
        println!("compile target  {}", target().unwrap_or("unknown"));
        println!("x run     xhost  {host}\nx test    xtest  {test}");
        println!("only the files in this directory and their target headers were checked; no tool was run, and their origin, ABI and the system version were not verified");
    } else {
        println!(
            "{}",
            serde_json::json!({"version":1,"target":target(),"xhost":host,"xtest":test,"executed":false})
        );
    }
    ExitCode::from(u8::from(host != "header_match" || test != "header_match"))
}
