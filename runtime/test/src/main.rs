//! 单次进程只执行一个测试，超时交给父进程处理。
use serde_json::{json, Value};
use std::{env, path::PathBuf, process::ExitCode};
use x_runtime::{ActReport, Runtime};

fn arguments() -> Option<(PathBuf, PathBuf, usize, bool)> {
    let mut args = env::args_os().skip(1);
    let image = PathBuf::from(args.next()?);
    let mut images = None;
    let mut number = None;
    let mut first = false;
    while let Some(key) = args.next() {
        match key.to_str()? {
            "--images" if images.is_none() => images = Some(PathBuf::from(args.next()?)),
            "--test" if number.is_none() => number = Some(args.next()?.to_str()?.parse().ok()?),
            "--undo" if !first && args.next()? == "first" => first = true,
            _ => return None,
        }
    }
    Some((image, images?, number?, first))
}

/// 名字和 JSON 文本组成的对象。
fn object(values: Vec<(String, String)>) -> Value {
    let value = |(k, v): (String, String)| Some((k, serde_json::from_str(&v).ok()?));
    Value::Object(values.into_iter().filter_map(value).collect())
}

fn main() -> ExitCode {
    // 启动它的 `x` 被强行结束时，测试也要跟着结束，不然死循环的测试会一直占着处理器。
    // Windows 上由作业对象负责。
    // SAFETY: 只设置本进程。
    #[cfg(target_os = "linux")]
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
    }
    let Some((image, images, n, first)) = arguments() else {
        eprintln!("usage: xtest <module.tests.xs> --images <directory> --test <number> [--undo first]");
        return ExitCode::from(2);
    };
    match x_runtime::thread("x-main").spawn(move || run(image, images, n, first)) {
        Ok(main) => main.join().unwrap_or_else(|_| ExitCode::from(101)),
        Err(e) => {
            eprintln!("xtest: cannot start the main thread: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(image: PathBuf, images: PathBuf, n: usize, first: bool) -> ExitCode {
    let out = match Runtime::run_unit_test(&image, &images, n, first, Box::new(x_agent::TestCodec)) {
        Ok(report) => {
            let mut out =
                json!({"status":if report.reason.is_some(){"fail"}else{"pass"},"logs":report.logs});
            if report.reason.is_none() {
                let act = |a: ActReport| json!({"strand":a.strand,"start":object(a.start),"end":object(a.end)});
                out["swap"] = json!(report.swap);
                out["acts"] = report.acts.into_iter().map(act).collect();
            }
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
                        .map(|s| serde_json::from_str(s).unwrap_or_else(|_| json!("(cannot be shown)")))
                        .collect(),
                )
            }
            out
        }
        Err(e) => {
            json!({"status":"fail","reason":"weave","message":e,"logs":[]})
        }
    };
    println!("{out}");
    if out["status"] == "pass" {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
