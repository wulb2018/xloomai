//! Offline direct-child observations. No shell, user commands or process IDs.
#![forbid(unsafe_code)]

use std::env;
use std::io::{self, Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const ARGS: [&str; 7] = [
    "",
    "two words",
    "a\"b",
    "end\\",
    "two words\\",
    "中文",
    "a\\\"b",
];
const BINARY: &[u8] = &[65, 0, 255, 128, 66];
const STREAM: usize = 16 * 1024;
const LIMIT: usize = 32 * 1024;
const WAIT: Duration = Duration::from_secs(3);
const STOP: Duration = Duration::from_millis(100);
const KEYS: [&str; 5] = [
    "X147_KEEP",
    "X147_EMPTY",
    "X147_OVERRIDE",
    "X147_REMOVE",
    "X147_ABSENT",
];

fn sample_env() -> Vec<String> {
    KEYS.iter()
        .map(|key| match env::var(key) {
            Err(env::VarError::NotPresent) => "<missing>".to_string(),
            Ok(s) if matches!(s.as_str(), "parent" | "child" | "" | "keep") => s,
            _ => "<unexpected>".to_string(),
        })
        .collect()
}

fn emit(stream: impl Write, bytes: &[u8]) -> io::Result<()> {
    let mut stream = stream;
    stream.write_all(bytes)?;
    stream.flush()
}

#[cfg(unix)]
fn opaque() -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(vec![65, 255, 32, 128, 66])
}

#[cfg(windows)]
fn opaque() -> std::ffi::OsString {
    use std::os::windows::ffi::OsStringExt;
    std::ffi::OsString::from_wide(&[65, 0xd800, 32, 0xdc00, 66])
}

fn helper(mode: &str) -> io::Result<i32> {
    match mode {
        "opaque" => {
            let value = env::args_os().nth(2).unwrap();
            if value != opaque() || value.to_str().is_some() {
                return Err(io::Error::other("argument changed"));
            }
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStrExt;
                println!("{:?}", value.as_bytes());
            }
            #[cfg(windows)]
            {
                use std::os::windows::ffi::OsStrExt;
                println!("{:?}", value.encode_wide().collect::<Vec<_>>());
            }
        }
        "args" => {
            let args: Vec<_> = env::args().skip(2).collect();
            println!("{args:?}");
        }
        "override" | "clear" => {
            println!("{:?}", sample_env());
            println!("{}", env::current_dir()?.ends_with("child"));
        }
        "empty" | "binary" | "hold" => {
            let mut buf = vec![0; if mode == "binary" { BINARY.len() } else { 0 }];
            io::stdin().read_exact(&mut buf)?;
            emit(io::stdout(), b"R")?;
            // Remain blocked until the parent closes its writer or requests termination.
            if io::stdin().read(&mut [0])? != 0 {
                return Ok(3);
            }
            emit(io::stdout(), &buf)?;
        }
        "early" => {
            io::stdin().read_exact(&mut [0])?;
            let result = emit(io::stdout(), BINARY);
            match result {
                Ok(()) => eprintln!("ok"),
                Err(e) if cfg!(l42) => {
                    if e.kind() != io::ErrorKind::BrokenPipe {
                        return Err(e);
                    }
                    eprintln!("{}", e.raw_os_error().expect("pipe code"));
                }
                Err(e) => eprintln!("{:?}", e.kind()),
            }
        }
        "dual" => {
            let out = thread::spawn(|| emit(io::stdout(), &[0xa5; STREAM]));
            let err = emit(io::stderr(), &[0x5a; STREAM]);
            out.join().unwrap()?;
            err?;
        }
        "nonzero" => return Ok(23),
        _ => return Ok(2),
    }
    Ok(0)
}

// Keep ownership even if a pipe setup, timeout or validation step fails.
struct Direct(Child);
impl Drop for Direct {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

fn poll_until(child: &mut Child, end: Instant) -> io::Result<Option<ExitStatus>> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= end {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(2));
    }
}

fn drain(reader: impl Read) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    reader.take(LIMIT as u64 + 1).read_to_end(&mut buf)?;
    if buf.len() > LIMIT {
        return Err(io::Error::other("pipe limit"));
    }
    Ok(buf)
}

fn run(mode: &str) -> io::Result<()> {
    let mut cmd = Command::new(env::current_exe()?);
    cmd.arg(mode)
        .current_dir("child")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match mode {
        "args" => {
            cmd.args(ARGS);
        }
        "opaque" => {
            cmd.arg(opaque()).env_clear();
        }
        "override" => {
            cmd.env("X147_EMPTY", "")
                .env("X147_OVERRIDE", "child")
                .env_remove("X147_REMOVE");
        }
        "clear" => {
            cmd.env("X147_KEEP", "child").env_clear();
        }
        _ => {
            cmd.env_clear();
        }
    }
    let mut guard = Direct(cmd.spawn()?);
    let child = &mut guard.0;
    let end = Instant::now() + WAIT;
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let error = child.stderr.take().unwrap();
    let gated = matches!(mode, "empty" | "binary" | "hold");
    let (tx, rx) = mpsc::channel();
    let stdout = if mode == "early" {
        drop(output);
        None
    } else {
        Some(thread::spawn(move || {
            if gated {
                let mut ready = [0];
                output.read_exact(&mut ready)?;
                let _ = tx.send(ready[0]);
            }
            drain(output)
        }))
    };
    let stderr = thread::spawn(move || drain(error));
    if mode == "binary" {
        input.write_all(BINARY)?;
    }
    if mode == "early" {
        input.write_all(&[1])?;
    }
    if gated {
        let ready = rx
            .recv_timeout(end.saturating_duration_since(Instant::now()))
            .map_err(|_| io::Error::other("ready timeout"))?;
        if ready != b'R' || child.try_wait()?.is_some() {
            return Err(io::Error::other("not waiting for input"));
        }
        println!("{mode}.pending_before_close\ttrue");
    }
    if mode == "hold" {
        if poll_until(child, Instant::now() + STOP)?.is_some() {
            return Err(io::Error::other("early exit"));
        }
        child.kill()?;
        println!("hold.stop_requested\ttrue");
    }
    drop(input);
    let observed =
        poll_until(child, end)?.ok_or_else(|| io::Error::other("child did not finish in time"))?;
    let status = child.wait()?;
    if observed != status || child.wait()? != status {
        return Err(io::Error::other("inconsistent wait"));
    }
    let out = stdout
        .map(|t| t.join().unwrap())
        .transpose()?
        .unwrap_or_default();
    let err = stderr.join().unwrap()?;
    println!("{mode}.success\t{}", status.success());
    println!(
        "{mode}.code\t{}",
        status.code().map_or("null".into(), |code| code.to_string())
    );
    println!("{mode}.poll_wait_repeat_equal\ttrue");
    if !matches!(mode, "dual" | "early") && !err.is_empty() {
        return Err(io::Error::other("unexpected stderr"));
    }
    match mode {
        "opaque" => {
            if !status.success() {
                return Err(io::Error::other("opaque child"));
            }
            println!("opaque.units\t{}", String::from_utf8_lossy(&out).trim());
        }
        "early" if cfg!(l42) => {
            let raw: i32 = String::from_utf8_lossy(&err).trim().parse().unwrap();
            println!("early.raw\t{raw}");
            println!("early.writer_result\t\"BrokenPipe\"");
        }
        "args" => {
            if out.len() > 512 {
                return Err(io::Error::other("argument length"));
            }
            println!("args.received\t{}", String::from_utf8_lossy(&out).trim());
        }
        "override" | "clear" => {
            let text = String::from_utf8_lossy(&out);
            let mut lines = text.lines();
            println!("{mode}.values\t{}", lines.next().unwrap_or("null"));
            println!("{mode}.child_cwd\t{}", lines.next().unwrap_or("null"));
        }
        "empty" | "binary" => {
            println!("{mode}.received\t{out:?}");
            println!("{mode}.eof\t{}", status.success());
        }
        "early" => println!(
            "early.writer_result\t{:?}",
            String::from_utf8_lossy(&err).trim()
        ),
        "dual" => {
            println!("dual.lengths\t{:?}", [out.len(), err.len()]);
            println!(
                "dual.content_equal\t{}",
                out == [0xa5; STREAM] && err == [0x5a; STREAM]
            );
        }
        "hold" => {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                println!(
                    "hold.signal\t{}",
                    status.signal().map_or("null".into(), |n| n.to_string())
                );
            }
        }
        _ => {}
    }
    Ok(())
}

fn main() -> io::Result<()> {
    if let Some(mode) = env::args_os().nth(1) {
        std::process::exit(helper(mode.to_str().unwrap())?);
    }
    let cwd = env::current_dir()?;
    std::fs::create_dir("child")?;
    println!("args.sent\t{ARGS:?}");
    println!("env.keys\t{KEYS:?}");
    println!("env.before\t{:?}", sample_env());
    println!("binary.sent\t{BINARY:?}");
    println!("hold.timeout_ms\t{}", STOP.as_millis());
    for mode in [
        "args", "override", "clear", "empty", "binary", "early", "dual", "nonzero", "hold",
    ] {
        run(mode)?;
    }
    if cfg!(l42) {
        run("opaque")?;
    }
    println!("env.after\t{:?}", sample_env());
    println!("env.parent_cwd_unchanged\t{}", env::current_dir()? == cwd);
    // Absolute nonexistent name in the driver's new directory. No PATH search.
    match Command::new(cwd.join("absent-147.exe")).env_clear().spawn() {
        Err(e) => {
            if cfg!(l42) {
                println!("missing.raw\t{}", e.raw_os_error().expect("spawn code"));
            }
            println!("missing.error\t{:?}", format!("{:?}", e.kind()));
        }
        Ok(child) => {
            let _guard = Direct(child);
            return Err(io::Error::other("unexpected executable"));
        }
    }
    Ok(())
}
