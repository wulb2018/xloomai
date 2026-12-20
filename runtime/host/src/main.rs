//! 一次性宿主。按命令行顺序操作可信镜像，退出前统一拆出。
use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;
use x_runtime::{Event, Runtime, State, StrandId};

const USAGE: &str = "用法：xhost [--wait-ms 毫秒] <线.xs> ... [操作 ...]
按出现顺序织入可信的 Windows x64 镜像，编号从 1 开始。操作可以和镜像交错。
  --tools                 列出当前 ABI v5/v6 工具
  --call 编号.工具[=整数]  调用零参数或单 I64 参数、返回 I64 的普通工具
  --remove 编号            拆出该线，其他编号保持原样
  --replace 编号 线.xs     事务式换线，沿用编号
每次调用前和退出前最多等待指定的毫秒数，默认 0。退出时拆出剩余的线。";

enum Action {
    Weave(PathBuf),
    Tools,
    Call(usize, String, Option<i64>),
    Remove(usize),
    Replace(usize, PathBuf),
}

fn image(path: OsString) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("xs"))
    {
        return Err(format!("需要 .xs 镜像，收到 {}", path.display()));
    }
    Ok(path)
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<(Duration, Vec<Action>), String> {
    let mut actions = vec![];
    let mut wait = Duration::ZERO;
    let mut live = vec![];
    while let Some(arg) = args.next() {
        let mut next = || {
            args.next()
                .ok_or_else(|| format!("{} 缺少参数", arg.to_string_lossy()))
        };
        let index = |s: &str| {
            s.parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .filter(|&i| live.get(i) == Some(&true))
                .ok_or_else(|| format!("无效或已拆出的线编号 {s}"))
        };
        let action = match arg.to_str() {
            Some("--wait-ms") if actions.is_empty() => {
                let ms = next()?
                    .to_string_lossy()
                    .parse::<u32>()
                    .map_err(|_| "--wait-ms 需要非负的 32 位整数")?;
                wait = Duration::from_millis(ms.into());
                continue;
            }
            Some("--tools") => Action::Tools,
            Some("--remove") => {
                let i = index(&next()?.to_string_lossy())?;
                live[i] = false;
                Action::Remove(i)
            }
            Some("--replace") => {
                Action::Replace(index(&next()?.to_string_lossy())?, image(next()?)?)
            }
            Some("--call") => {
                let spec = next()?;
                let (slot, tool) = spec
                    .to_str()
                    .and_then(|s| s.split_once('.'))
                    .ok_or("需要 编号.工具[=整数]")?;
                let (name, value) = match tool.split_once('=') {
                    Some((name, v)) => (
                        name,
                        Some(
                            v.parse::<i64>()
                                .map_err(|_| "参数超出 I64 范围或格式不对")?,
                        ),
                    ),
                    None => (tool, None),
                };
                if name.is_empty() {
                    return Err("缺少工具名".into());
                }
                Action::Call(index(slot)?, name.to_owned(), value)
            }
            _ => {
                live.push(true);
                Action::Weave(image(arg)?)
            }
        };
        actions.push(action);
    }
    if live.is_empty() {
        return Err("缺少线镜像".into());
    }
    Ok((wait, actions))
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1).peekable();
    if matches!(args.peek().and_then(|a| a.to_str()), Some("-h" | "--help")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (wait, actions) = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(actions, wait) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xhost：{e}");
            ExitCode::FAILURE
        }
    }
}

fn call(rt: &Runtime, id: StrandId, name: &str, value: Option<i64>) -> Result<i64, String> {
    let info = rt.image_info(id).ok_or("该线没有 v5/v6 工具表")?;
    let sig = info
        .tools
        .get(name)
        .ok_or_else(|| format!("未声明的工具 {name}"))?;
    let args = match value {
        None if sig == "() -> I64" => vec![],
        Some(v)
            if sig
                .strip_prefix('(')
                .and_then(|s| s.strip_suffix(": I64) -> I64"))
                .is_some_and(|p| {
                    !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_')
                }) =>
        {
            v.to_le_bytes().to_vec()
        }
        _ => return Err(format!("参数不匹配或 --call 尚不支持该签名 {name}{sig}")),
    };
    // 仅允许上述两个无指针的完整签名。Win64 单个 I64 参数和结果各占 8 字节。
    let output = unsafe { rt.invoke_tool_v5(id, name, args, 8) }?;
    Ok(i64::from_le_bytes(
        output.bytes().try_into().map_err(|_| "结果长度无效")?,
    ))
}

fn run(actions: Vec<Action>, wait: Duration) -> Result<(), String> {
    let rt = Runtime::new()?;
    let mut slots: Vec<Option<(PathBuf, StrandId)>> = Vec::new();
    let mut output = io::stdout().lock();
    let mut failed = false;
    let mut report = |output: &mut dyn Write| -> Result<(), String> {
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
    // 编号在执行前已检查。允许消费方先到，所有操作完成后再判断剩余线的状态。
    let result = (|| {
        for action in actions {
            match action {
                Action::Weave(path) => {
                    let id = rt.weave(&path)?;
                    slots.push(Some((path, id)));
                }
                Action::Remove(i) => rt.unweave(slots[i].take().unwrap().1),
                Action::Replace(i, path) => {
                    let id = rt.reweave(slots[i].as_ref().unwrap().1, &path)?;
                    slots[i] = Some((path, id));
                }
                Action::Tools => {
                    for (i, slot) in slots.iter().enumerate() {
                        if let Some(info) = slot.as_ref().and_then(|(_, id)| rt.image_info(*id)) {
                            for (name, sig) in info.tools {
                                writeln!(output, "{}.{name}{sig}", i + 1)
                                    .map_err(|e| e.to_string())?;
                            }
                        }
                    }
                }
                Action::Call(i, name, arg) => {
                    let id = slots[i].as_ref().unwrap().1;
                    // v5 的 during 挂起时仍持有队列执行权。编排线程不能在这里
                    // 阻塞等自己之后才会处理的唤醒，依赖端口也可能处于这种状态。
                    if !rt.run_until(wait, |rt| !rt.has_pending()) {
                        return Err(format!("调用 {}.{name} 前等待超时", i + 1));
                    }
                    if rt.state(id) != Some(State::Active) {
                        return Err(format!("线 {} 尚未生效", i + 1));
                    }
                    let v = call(&rt, id, &name, arg)?;
                    report(&mut output)?;
                    writeln!(output, "{}.{name} = {v}", i + 1).map_err(|e| e.to_string())?;
                }
            }
            report(&mut output)?;
        }
        let settled = rt.run_until(wait, |rt| !rt.has_pending());
        report(&mut output)?;
        for (path, id) in slots.iter().flatten() {
            match rt.state(*id) {
                Some(State::Active) => continue,
                Some(State::Inactive) => return Err(format!("{} 仍在等待依赖", path.display())),
                Some(State::Loading) => return Err(format!("{} 仍在等待唤醒", path.display())),
                _ => return Err(format!("{} 未能生效", path.display())),
            }
        }
        if !settled {
            return Err("条件块或静止点动作仍在等待唤醒".into());
        }
        Ok(())
    })();
    rt.unweave_all();
    report(&mut output)?;
    result?;
    if failed {
        return Err("运行期间发生故障或镜像未能解除映射".into());
    }
    Ok(())
}
