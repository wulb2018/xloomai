//! 一次性宿主。输入是可信的原生线镜像，事件按运行时记录顺序输出。

use std::env;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;
use x_runtime::{Event, Runtime, State};

const USAGE: &str = "用法：xhost [--wait-ms 毫秒] <线.xs> ...\n\
    依次织入可信的 Windows x64 线镜像，打印事件，最后按依赖顺序拆出。\n\
    默认不等待外部唤醒。全部线都生效且正常拆出时返回 0。";

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1).peekable();
    let mut wait = Duration::ZERO;
    match args.peek().and_then(|a| a.to_str()) {
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("--wait-ms") => {
            args.next();
            let Some(ms) = args.next().and_then(|s| s.to_str()?.parse::<u32>().ok()) else {
                eprintln!("--wait-ms 需要非负的 32 位整数。\n{USAGE}");
                return ExitCode::from(2);
            };
            wait = Duration::from_millis(ms.into());
        }
        _ => {}
    }
    let paths: Vec<_> = args.map(PathBuf::from).collect();
    if paths.is_empty()
        || paths
            .iter()
            .any(|p| !p.extension().is_some_and(|s| s.eq_ignore_ascii_case("xs")))
    {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    match run(&paths, wait) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xhost：{e}");
            ExitCode::FAILURE
        }
    }
}

fn run(paths: &[PathBuf], wait: Duration) -> Result<(), String> {
    let rt = Runtime::new()?;
    let mut ids = Vec::new();
    let mut output = io::stdout().lock();
    let mut failed = false;
    let mut report = || -> Result<(), String> {
        for event in rt.take_events() {
            failed |= matches!(
                event,
                Event::Failed { .. }
                    | Event::Fault { .. }
                    | Event::Removed {
                        unmapped: Some(false),
                        ..
                    }
            );
            writeln!(output, "{event:?}").map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    // 消费方可以先到，等所有输入处理完才判断是否缺依赖。
    let result = (|| {
        for path in paths {
            ids.push(rt.weave(path)?);
            report()?;
        }
        rt.run_until(wait, |rt| !rt.has_pending());
        report()?;
        for (path, id) in paths.iter().zip(&ids) {
            match rt.state(*id) {
                Some(State::Active) => continue,
                Some(State::Inactive) => return Err(format!("{} 仍在等待依赖", path.display())),
                Some(State::Loading) => return Err(format!("{} 仍在等待唤醒", path.display())),
                _ => return Err(format!("{} 未能生效", path.display())),
            }
        }
        Ok(())
    })();
    // 即使某份镜像被拒绝，也要撤销此前的效应并输出拆出事件。
    rt.unweave_all();
    report()?;
    result?;
    if failed {
        return Err("运行期间发生故障或镜像未能解除映射".into());
    }
    Ok(())
}
