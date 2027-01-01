//! 把有问题的例子缩短：删掉一段，问题还在就留着短的。每次都另起一个进程判定，栈溢出、卡住也接得住。

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// 子进程自己死掉时，是什么问题。
pub fn death(code: Option<i32>) -> (String, String) {
    match code {
        Some(super::MEMORY_EXIT) => ("out of memory".into(), format!("over {} MB", super::MEMORY >> 20)),
        // Windows 的栈溢出；Linux 上是信号，没有退出码。
        Some(-1073741571) | None => ("stack overflow".into(), "recursion too deep".into()),
        Some(c) => (format!("process ended {c}"), format!("exit code {c:#x}")),
    }
}

/// 这段代码有哪些问题。
fn kinds(path: &Path, text: &str) -> Vec<String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = super::root().join("target/fuzz/tmp");
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join(format!("s{}_{}.x", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    if std::fs::write(&file, text).is_err() {
        return vec![];
    }
    let result = (|| {
        let out = file.with_extension("out");
        let mut child = Command::new(std::env::current_exe().ok()?)
            .args(["file".as_ref(), file.as_os_str(), "--as".as_ref(), path.as_os_str()])
            .stdin(Stdio::null())
            .stdout(std::fs::File::create(&out).ok()?)
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let end = Instant::now() + super::LIMIT;
        let status = loop {
            if let Some(s) = child.try_wait().ok()? {
                break s;
            }
            if Instant::now() > end {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&out);
                return Some(vec!["hang".to_string()]);
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        let said = std::fs::read_to_string(&out).unwrap_or_default();
        let _ = std::fs::remove_file(&out);
        Some(match status.code() {
            Some(0) => vec![],
            Some(1) => said.lines().filter_map(|l| Some(l.split_once('\t')?.0.to_string())).collect(),
            code => vec![death(code).0],
        })
    })();
    let _ = std::fs::remove_file(&file);
    result.unwrap_or_default()
}

pub fn kind_of(path: &Path, text: &str) -> Option<String> {
    kinds(path, text).into_iter().next()
}

/// 先整行地删，再整个记号地删，最后一个字符一个字符地删；每一种都从大段试到小段。
pub fn shrink(path: &Path, text: &str, kind: &str, time: Duration) -> String {
    let end = Instant::now() + time;
    let still = |t: &str| Instant::now() < end && kinds(path, t).iter().any(|k| k == kind);
    if !still(text) {
        return text.to_string();
    }
    let mut best = text.to_string();
    let cut: [fn(&str) -> Vec<String>; 3] = [
        |t| t.split_inclusive('\n').map(str::to_string).collect(),
        super::gen::split,
        |t| t.chars().map(String::from).collect(),
    ];
    loop {
        let before = best.len();
        for f in cut {
            let mut parts = f(&best);
            let mut size = parts.len().div_ceil(2);
            while size > 0 && Instant::now() < end {
                let mut i = 0;
                while i < parts.len() {
                    let to = (i + size).min(parts.len());
                    let less: String = parts[..i].iter().chain(&parts[to..]).map(String::as_str).collect();
                    if still(&less) {
                        parts.drain(i..to);
                        best = less;
                    } else {
                        i = to;
                    }
                }
                size = if size == 1 { 0 } else { size.div_ceil(2) };
            }
        }
        if best.len() == before || Instant::now() >= end {
            return best;
        }
    }
}
