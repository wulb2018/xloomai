//! 运行一个程序，量它用了多久、多少处理器时间、最多用了多少内存。

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct Used {
    pub time: Duration,
    pub cpu: Duration,
    pub memory: u64,
    pub output: String,
}

pub fn run(c: &mut Command) -> Result<Used, String> {
    let program = c.get_program().to_string_lossy().into_owned();
    let start = Instant::now();
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{program}: {e}"))?;
    let mut errors = child.stderr.take().expect("just set to a pipe");
    let errors = std::thread::spawn(move || {
        let mut s = vec![];
        let _ = std::io::Read::read_to_end(&mut errors, &mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    let mut said = vec![];
    let _ = std::io::Read::read_to_end(child.stdout.as_mut().expect("just set to a pipe"), &mut said);
    let (ok, cpu, memory) = wait(&mut child)?;
    let time = start.elapsed();
    let output = String::from_utf8_lossy(&said).into_owned();
    if !ok {
        return Err(format!("{program} failed: {}{}", output, errors.join().unwrap_or_default()));
    }
    Ok(Used { time, cpu, memory, output })
}

#[cfg(windows)]
fn wait(child: &mut std::process::Child) -> Result<(bool, Duration, u64), String> {
    use std::os::windows::io::AsRawHandle;

    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        peak: usize,
        rest: [usize; 7],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn K32GetProcessMemoryInfo(process: *mut std::ffi::c_void, out: *mut Memory, size: u32) -> i32;
        fn GetProcessTimes(process: *mut std::ffi::c_void, created: *mut u64, ended: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    }

    let status = child.wait().map_err(|e| e.to_string())?;
    let mut m = Memory { size: std::mem::size_of::<Memory>() as u32, ..Default::default() };
    let (mut a, mut b, mut kernel, mut user) = (0, 0, 0, 0);
    // SAFETY: 句柄在 `child` 丢掉以前一直有效，进程结束以后也能查；几个输出都够大。
    let ok = unsafe { K32GetProcessMemoryInfo(child.as_raw_handle(), &mut m, m.size) != 0 && GetProcessTimes(child.as_raw_handle(), &mut a, &mut b, &mut kernel, &mut user) != 0 };
    if !ok {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok((status.success(), Duration::from_nanos((kernel + user) * 100), m.peak as u64))
}

#[cfg(target_os = "linux")]
fn wait(child: &mut std::process::Child) -> Result<(bool, Duration, u64), String> {
    // struct rusage：两个 timeval，然后是 14 个 long，第一个是内存峰值（KB）。
    extern "C" {
        fn wait4(pid: i32, status: *mut i32, options: i32, usage: *mut i64) -> i32;
    }
    let (mut status, mut usage) = (0, [0i64; 18]);
    // SAFETY: `usage` 正好是 x86_64 上 struct rusage 的大小。这个子进程别处不再等。
    if unsafe { wait4(child.id() as i32, &mut status, 0, usage.as_mut_ptr()) } < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let cpu = Duration::from_micros(((usage[0] + usage[2]) * 1_000_000 + usage[1] + usage[3]) as u64);
    Ok((status == 0, cpu, usage[4] as u64 * 1024))
}

/// 处理器的型号。
pub fn cpu() -> String {
    if cfg!(windows) {
        let out = Command::new("reg").args(["query", r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0", "/v", "ProcessorNameString"]).output();
        let out = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        out.split("REG_SZ").nth(1).unwrap_or("unknown").trim().to_string()
    } else {
        let all = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        all.lines().find_map(|l| l.strip_prefix("model name").and_then(|l| l.split_once(':'))).map_or("unknown".into(), |(_, v)| v.trim().to_string())
    }
}
