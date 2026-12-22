//! 单次进程只执行一个测试，超时交给父进程处理。
use serde_json::{json, Value};
use std::{env, path::PathBuf, process::ExitCode};
use x_runtime::Runtime;

fn arguments() -> Option<(PathBuf, PathBuf, usize)> {
    let mut args = env::args_os().skip(1);
    let image = PathBuf::from(args.next()?);
    let mut images = None;
    let mut number = None;
    while let Some(key) = args.next() {
        match key.to_str()? {
            "--images" if images.is_none() => images = Some(PathBuf::from(args.next()?)),
            "--test" if number.is_none() => number = Some(args.next()?.to_str()?.parse().ok()?),
            _ => return None,
        }
    }
    Some((image, images?, number?))
}
fn main() -> ExitCode {
    // 启动它的 `x` 被强行结束时，测试也要跟着结束，不然死循环的测试会一直占着处理器。
    // Windows 上由作业对象负责。
    // SAFETY: 只设置本进程。
    #[cfg(target_os = "linux")]
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
    }
    let Some((image, images, n)) = arguments() else {
        eprintln!("用法：xtest <模块.tests.xs> --images <目录> --test <序号>");
        return ExitCode::from(2);
    };
    let out = match Runtime::run_unit_test(&image, &images, n, Box::new(x_agent::TestCodec)) {
        Ok(report) => {
            let mut out =
                json!({"status":if report.reason.is_some(){"fail"}else{"pass"},"logs":report.logs});
            if let Some(reason) = report.reason {
                out["reason"] = json!(reason)
            }
            if !report.message.is_empty() {
                out["message"] = json!(report.message)
            }
            if let Some(id) = report.expect {
                out["expect"] = json!(id);
                out["values"] = Value::Array(
                    report
                        .values
                        .iter()
                        .map(|s| serde_json::from_str(s).unwrap_or_else(|_| json!("（不能显示）")))
                        .collect(),
                )
            }
            out
        }
        Err(e) => {
            json!({"status":"fail","reason":if e.contains("offline："){"offline"}else{"weave"},"message":e,"logs":[]})
        }
    };
    println!("{out}");
    if out["status"] == "pass" {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
