//! 按命令行顺序操作可信镜像，退出前统一拆出。`--control` 时一直运行，从标准输入收命令。
mod control;
mod inside;
mod keys;
mod start;
use std::collections::{BTreeSet, VecDeque};
use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use x_agent::{Notice, Resident, Response, Tools};
use x_runtime::{
    Allow, Approval, Environment, Event, ImageInfo, Runtime, Startup, State, Stdio, StrandId,
    ToolPairing,
};

const USAGE: &str = "usage: xhost [--virtual-time] [--wait-ms <ms>] <strand.xs> ... [operation ...]
       xhost [option ...] <strand.xs> ... --start N.tool [-- argument ...]
       xhost key ...           store, list and delete keys kept by the host, see xhost key --help
       xhost --version         show the version
Weaves trusted x64 images in the order given and numbers them N from 1. Operations can come between images.
  --stack <size>           stack per thread running strands, from 1m to 1g (default 16m)
  --memory <size>          total memory for all strands, at least 1m (unlimited by default). Use k, m or g in units of 1024
  --allow-net <pattern>    allow network access that the image declares; repeatable, off by default
  --allow-key Strand=name  let this strand use a key kept by the host; repeatable, off by default. Store it first with xhost key set
  --key-group <name>       the group to read keys from, xloom by default
  --allow-reweave <dir>    let strands replace themselves with images in this directory; repeatable, off by default
  --allow-manage Strand.key=<dir>  let this strand replace the provider of that dependency with images in the directory; repeatable, off by default
  --allow-insert Strand=<dir>  let this strand insert images from the directory and remove the ones it inserted; repeatable, off by default
  --allow-project Strand.key=<dir>  let this strand change, check, test and build the project through that dependency; repeatable, off by default
  --allow-read Strand.key=<dir>   allow reading through std.fs.Folder@1, std.system.Folder@1, std.system.Readers@1, std.os.Files@1,
                           std.os.Directory@1 or std.os.Changes@1; repeatable, off by default
  --allow-write Strand.key=<dir>  the same, and all but Readers and Changes can also write. Names that start with a dot and the places
                           used by --state and --versions stay closed
  --allow-program Strand.key=<full path>  let this strand run the program through that dependency (std.process.Program@1,
                           std.system.Program@1 or std.os.Sessions@1); repeatable, off by default. The program runs with your own
                           permissions, and the host cannot control what it does
  --allow-console Strand.key  let this strand use standard input, output and error through that dependency (std.cli.Terminal@1 or
                           std.system.Console@1); repeatable, off by default. Cannot be used with --control
  --allow-env Strand.key=[name,name]  let this strand read these environment variables, the arguments of the program and the current
                           directory through std.os.Environment@1; repeatable, off by default
  --project-images <dir>   where built images go, build in the project directory by default. To use them,
                           also allow this directory with --allow-manage or --allow-reweave
  --x <path>               the x that checks and builds projects, the one next to xhost by default
  --listen <declared>=<address>  change a listen address of an image
  --rpc-export N.give=<address>  export a remote interface, used with --serve-ms
  --rpc-connect N.need=<address>  install a proxy for this dependency
  --rpc-loopback           only for debugging on the loopback address, before the images; TLS is used by default
  --serve-ms <ms>          listen and serve for this long, then go on with the next operation
  --serve                  the same, until every resident tool has returned. Without resident tools it does not stop
  --keep-tool N.tool[=JSON]  resident tool: runs while the strand is active and starts again after the strand stops or is replaced,
                           until it returns by itself. Used with --serve or --serve-ms
  --versions <file>        record which images strands were replaced with and which strands were inserted, and use them next time
  --state <dir>            keep the data of `keep` here and use it next time. Only one xhost can use a directory at a time
  --virtual-time           run v6 images with their own virtual clock, without access to outside membranes
  --tools                  list the tools of the current ABI v5/v6 strands
  --call N.tool[=integer]  call a normal tool that takes nothing or one I64 and returns I64
  --tools-json             list active strands whose tool description matches the image. If a description is missing or from another
                           build, the others are still listed and the exit code is not 0
  --call-json N.tool=JSON  call a tool by its description. A preview tool only makes a draft
  --draft-ms <ms>          lifetime of the drafts that follow, until the command ends by default
  --approve <draft>        approve and submit this draft once
  --discard <draft>        discard this draft
                           These two also answer a request to replace or insert strands that needs more permissions. Write them
                           after the call that makes the request, with the request number, from 1. Without an answer it is refused
  --remove N               remove this strand; the other numbers stay the same
  --replace N <strand.xs>  replace a strand in a transaction and keep its number. The number also stays when a strand replaces itself
  --start N.tool [-- argument ...]  run a command line program: this tool takes one List[String] and its result becomes the exit code.
                           Standard input and output belong to the program, and the host writes only to standard error. Goes last, after
                           images only; everything after -- goes to the program. Requests that need approval are refused. Waits at
                           most 10000 ms for the strand to become active by default
  --control                keep running, read commands from standard input and write only answers and events to standard output,
                           one JSON object per line, for IDEs. Goes before the images; only --keep-tool, --serve and --draft-ms can follow
Waits at most the given time before each call and before exit, 0 by default and 10000 with --control. Removes all strands on exit.";

#[derive(Default)]
struct Config {
    stack: Option<usize>,
    memory: Option<usize>,
    loopback: bool,
    control: bool,
    wait: Option<Duration>,
    virtual_time: bool,
    allow: Vec<String>,
    keys: Vec<(String, String)>,
    group: Option<String>,
    reweave: Vec<PathBuf>,
    manage: Vec<(String, String, PathBuf)>,
    insert: Vec<(String, PathBuf)>,
    projects: Vec<(String, String, PathBuf)>,
    given: Vec<(String, String, Allow)>,
    consoles: Vec<(String, String)>,
    environments: Vec<(String, String, Vec<OsString>)>,
    /// 第几个镜像、工具名、交给程序的参数。
    start: Option<(usize, String, Vec<String>)>,
    images: Option<PathBuf>,
    x: Option<PathBuf>,
    versions: Option<PathBuf>,
    state: Option<PathBuf>,
    bind: std::collections::BTreeMap<String, String>,
}
enum Action {
    Rpc(bool, usize, String, std::net::SocketAddr),
    /// 不写时长就一直服务到常驻工具都结束。
    Serve(Option<Duration>),
    Keep(usize, String, String),
    Weave(PathBuf),
    Tools,
    ToolsJson,
    Json(usize, String, String),
    DraftTimeout(Duration),
    Decide(u64, bool),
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
        return Err(format!("expected an .xs image, found {}", path.display()));
    }
    Ok(path)
}

/// 只有授权对象名是文本。路径交给相应提供方原样处理，不能拿显示名选择对象。
fn path_grant(raw: &OsStr) -> Option<(&str, &OsStr)> {
    let bytes = raw.as_encoded_bytes();
    let eq = bytes.iter().position(|&b| b == b'=')?;
    let target = std::str::from_utf8(&bytes[..eq]).ok()?;
    // SAFETY: 取自同一个 OsStr，在 ASCII '=' 之后切开，保留到原串末尾。
    let path = unsafe { OsStr::from_encoded_bytes_unchecked(&bytes[eq + 1..]) };
    Some((target, path))
}

fn parse(
    mut args: impl Iterator<Item = OsString>,
    inside: usize,
) -> Result<(Config, Vec<Action>), String> {
    let mut actions = vec![];
    let mut config = Config::default();
    let mut live = vec![true; inside];
    while let Some(arg) = args.next() {
        let mut next = || {
            args.next()
                .ok_or_else(|| format!("{} needs a value", arg.to_string_lossy()))
        };
        let index = |s: &str| {
            s.parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .filter(|&i| live.get(i) == Some(&true))
                .ok_or_else(|| format!("invalid or removed strand number {s}"))
        };
        let action = match arg.to_str() {
            Some("--rpc-loopback") if actions.is_empty() => {
                config.loopback = true;
                continue;
            }
            Some(flag @ ("--rpc-export" | "--rpc-connect")) => {
                let raw = next()?;
                let (target, addr) = raw
                    .to_str()
                    .and_then(|s| s.split_once('='))
                    .ok_or("expected N.key=address")?;
                let (slot, key) = target.split_once('.').ok_or("expected N.key")?;
                Action::Rpc(
                    flag == "--rpc-export",
                    index(slot)?,
                    key.to_owned(),
                    addr.parse().map_err(|_| "an RPC address must be IP:port")?,
                )
            }
            Some("--virtual-time") if actions.is_empty() && !config.virtual_time => {
                config.virtual_time = true;
                continue;
            }
            Some("--control") if actions.is_empty() && !config.control => {
                config.control = true;
                continue;
            }
            Some(flag @ ("--stack" | "--memory")) if actions.is_empty() => {
                let raw = args.next().unwrap_or_default();
                let bytes = x_seal::size(flag, raw.to_str().unwrap_or_default())?;
                if flag == "--stack" {
                    config.stack = Some(bytes);
                } else {
                    config.memory = Some(bytes);
                }
                continue;
            }
            Some("--wait-ms") if actions.is_empty() => {
                let ms = next()?
                    .to_string_lossy()
                    .parse::<u32>()
                    .map_err(|_| "--wait-ms needs a 32-bit integer that is not negative")?;
                config.wait = Some(Duration::from_millis(ms.into()));
                continue;
            }
            Some("--allow-net") if actions.is_empty() => {
                config.allow.push(next()?.to_string_lossy().into_owned());
                continue;
            }
            Some("--allow-key") if actions.is_empty() => {
                let raw = next()?.to_string_lossy().into_owned();
                let (strand, key) = raw.split_once('=').ok_or("--allow-key needs Strand=name")?;
                config.keys.push((strand.to_owned(), key.to_owned()));
                continue;
            }
            Some("--allow-insert") if actions.is_empty() => {
                let raw = next()?;
                let (strand, dir) =
                    path_grant(&raw).ok_or("--allow-insert needs Strand=directory")?;
                config.insert.push((strand.to_owned(), dir.into()));
                continue;
            }
            Some("--key-group") if actions.is_empty() && config.group.is_none() => {
                config.group = Some(next()?.to_string_lossy().into_owned());
                continue;
            }
            Some("--allow-reweave") if actions.is_empty() => {
                config.reweave.push(next()?.into());
                continue;
            }
            Some(
                flag @ ("--allow-manage" | "--allow-project" | "--allow-read" | "--allow-write"
                | "--allow-program"),
            ) if actions.is_empty() => {
                let raw = next()?;
                let (strand, key, dir) = path_grant(&raw)
                    .and_then(|(who, dir)| who.rsplit_once('.').map(|(s, k)| (s, k, dir)))
                    .ok_or_else(|| {
                        let what = if flag == "--allow-program" {
                            "full path of the program"
                        } else {
                            "directory"
                        };
                        format!("{flag} needs Strand.key={what}")
                    })?;
                let (strand, key, dir) = (strand.to_owned(), key.to_owned(), dir.into());
                match flag {
                    "--allow-manage" => config.manage.push((strand, key, dir)),
                    "--allow-project" => config.projects.push((strand, key, dir)),
                    _ => {
                        if config.given.iter().any(|g| g.0 == strand && g.1 == key) {
                            return Err(format!("{strand}.{key} is granted twice"));
                        }
                        let allow = match flag {
                            "--allow-program" => Allow::Tool(dir),
                            _ => Allow::Place {
                                dir,
                                can_write: flag == "--allow-write",
                            },
                        };
                        config.given.push((strand, key, allow));
                    }
                }
                continue;
            }
            Some("--allow-console") if actions.is_empty() => {
                let raw = next()?;
                let (strand, key) = raw
                    .to_str()
                    .and_then(|s| s.rsplit_once('.'))
                    .filter(|(s, k)| !s.is_empty() && !k.is_empty() && !k.contains('='))
                    .ok_or("--allow-console needs Strand.key")?;
                config.consoles.push((strand.to_owned(), key.to_owned()));
                continue;
            }
            Some("--allow-env") if actions.is_empty() => {
                let raw = next()?;
                let (strand, key, names) = raw
                    .to_str()
                    .and_then(|s| s.split_once('='))
                    .and_then(|(who, names)| who.rsplit_once('.').map(|(s, k)| (s, k, names)))
                    .ok_or("--allow-env needs Strand.key=name,name")?;
                let names = names.split(',').map(str::trim).filter(|n| !n.is_empty());
                let names = names.map(OsString::from).collect();
                config
                    .environments
                    .push((strand.to_owned(), key.to_owned(), names));
                continue;
            }
            Some("--start") => {
                let spec = next()?;
                let (slot, tool) = spec
                    .to_str()
                    .and_then(|s| s.split_once('.'))
                    .filter(|(_, tool)| !tool.is_empty())
                    .ok_or("--start needs N.tool")?;
                let slot = index(slot)?;
                if args.next().is_some_and(|a| a != "--") {
                    return Err(
                        "--start goes last; write -- before the arguments of the program".into(),
                    );
                }
                let text = |a: OsString| {
                    a.into_string().map_err(|a| {
                        format!(
                            "the argument {} of the program is not valid Unicode",
                            a.to_string_lossy()
                        )
                    })
                };
                let given = args.by_ref().map(text).collect::<Result<_, _>>()?;
                config.start = Some((slot, tool.to_owned(), given));
                break;
            }
            Some("--project-images") if actions.is_empty() && config.images.is_none() => {
                config.images = Some(next()?.into());
                continue;
            }
            Some("--x") if actions.is_empty() && config.x.is_none() => {
                config.x = Some(next()?.into());
                continue;
            }
            Some("--listen") if actions.is_empty() => {
                let raw = next()?;
                let (from, to) = raw
                    .to_str()
                    .and_then(|s| s.split_once('='))
                    .ok_or("--listen needs declared-address=address")?;
                if config.bind.insert(from.to_owned(), to.to_owned()).is_some() {
                    return Err("a listen address is overridden twice".into());
                }
                continue;
            }
            Some("--versions") if actions.is_empty() && config.versions.is_none() => {
                config.versions = Some(next()?.into());
                continue;
            }
            Some("--state") if actions.is_empty() && config.state.is_none() => {
                config.state = Some(next()?.into());
                continue;
            }
            Some("--serve-ms") => Action::Serve(Some(Duration::from_millis(
                next()?
                    .to_string_lossy()
                    .parse::<u32>()
                    .map_err(|_| "--serve-ms needs a number of milliseconds")?
                    .into(),
            ))),
            Some("--serve") => Action::Serve(None),
            Some("--keep-tool") => {
                let spec = next()?;
                let (slot, tail) = spec
                    .to_str()
                    .and_then(|s| s.split_once('.'))
                    .ok_or("--keep-tool needs N.tool[=JSON]")?;
                let (name, json) = tail.split_once('=').unwrap_or((tail, "{}"));
                if name.is_empty() {
                    return Err("missing tool name".into());
                }
                Action::Keep(index(slot)?, name.to_owned(), json.to_owned())
            }
            Some("--tools") => Action::Tools,
            Some("--tools-json") => Action::ToolsJson,
            Some("--draft-ms") => Action::DraftTimeout(Duration::from_millis(
                next()?
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| "invalid draft lifetime")?,
            )),
            Some("--approve" | "--discard") => Action::Decide(
                next()?
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| "invalid draft number")?,
                arg == "--approve",
            ),
            Some("--call-json") => {
                let spec = next()?;
                let (slot, tail) = spec
                    .to_str()
                    .and_then(|s| s.split_once('.'))
                    .ok_or("expected N.tool=JSON")?;
                let (name, json) = tail
                    .split_once('=')
                    .filter(|(name, _)| !name.is_empty())
                    .ok_or("expected tool=JSON")?;
                Action::Json(index(slot)?, name.to_owned(), json.to_owned())
            }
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
                    .ok_or("expected N.tool[=integer]")?;
                let (name, value) = match tool.split_once('=') {
                    Some((name, v)) => (
                        name,
                        Some(
                            v.parse::<i64>()
                                .map_err(|_| "the argument is not a valid I64")?,
                        ),
                    ),
                    None => (tool, None),
                };
                if name.is_empty() {
                    return Err("missing tool name".into());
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
    if config.control && config.virtual_time {
        return Err("--control cannot be used with --virtual-time".into());
    }
    if config.start.is_some() {
        if config.control || config.virtual_time {
            return Err("--start cannot be used with --control or --virtual-time".into());
        }
        if !actions.iter().all(|a| matches!(a, Action::Weave(_))) {
            return Err("only images can come before --start".into());
        }
    }
    if config.control && !config.consoles.is_empty() {
        return Err("--allow-console cannot be used with --control, which uses standard input and output for its commands".into());
    }
    if config.state.is_some() && config.virtual_time {
        return Err("--state cannot be used with --virtual-time".into());
    }
    if live.is_empty() {
        return Err("missing strand image".into());
    }
    Ok((config, actions))
}

static NAME: OnceLock<String> = OnceLock::new();

pub(crate) fn name() -> &'static str {
    NAME.get().map_or("xhost", String::as_str)
}

/// 普通宿主保留原来的文字，程序文件里的宿主消息才补上程序名。
pub(crate) fn say(text: impl std::fmt::Display) {
    if let Some(name) = NAME.get() {
        eprintln!("{name}: {text}");
    } else {
        eprintln!("{text}");
    }
}

fn main() -> ExitCode {
    match x_seal::own() {
        Ok(None) => {}
        Ok(Some(program)) => return inside::launch(Ok(program)),
        Err(fault) => return inside::launch(Err(fault)),
    }
    let mut args = env::args_os().skip(1).peekable();
    if matches!(args.peek().and_then(|a| a.to_str()), Some("-h" | "--help")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.peek().is_some_and(|a| a == "--version") {
        println!("xhost {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args.next_if(|a| a == "key").is_some() {
        let args: Vec<_> = args.map(|a| a.to_string_lossy().into_owned()).collect();
        if matches!(args[..], [ref a] if a == "-h" || a == "--help") {
            println!("{}", keys::USAGE);
            return ExitCode::SUCCESS;
        }
        return match keys::run(args.into_iter()) {
            Some(Ok(())) => ExitCode::SUCCESS,
            Some(Err(e)) => {
                eprintln!("{}: {e}", name());
                ExitCode::FAILURE
            }
            None => {
                eprintln!("{}", keys::USAGE);
                ExitCode::from(2)
            }
        };
    }
    let (config, actions) = match parse(args, 0) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    launch(actions, config, vec![])
}

fn launch(actions: Vec<Action>, config: Config, inside: Vec<start::Woven>) -> ExitCode {
    if let Some(bytes) = config.stack {
        x_runtime::set_stack(bytes);
    }
    let main = match x_runtime::thread("x-main").spawn(move || run(actions, config, inside)) {
        Ok(main) => main,
        Err(e) => {
            eprintln!("{}: cannot start the main thread: {e}", name());
            return ExitCode::FAILURE;
        }
    };
    match main.join() {
        Err(_) => ExitCode::from(101),
        Ok(Ok(code)) => code,
        Ok(Err(e)) => {
            eprintln!("{}: {e}", name());
            ExitCode::FAILURE
        }
    }
}

/// 缺的依赖里能由命令行放行的，写出要加的选项，接在原因后面。
fn hints(rt: &Runtime, id: StrandId, console: bool) -> String {
    if NAME.get().is_some() {
        return String::new();
    }
    let Some(strand) = rt.strand_name(id) else {
        return String::new();
    };
    let option = |(key, iface): (String, String)| {
        let at = format!("{strand}.{key}");
        Some(match iface.as_str() {
            "std.fs.Folder" | "std.system.Folder" | "std.os.Files" | "std.os.Directory" => {
                format!("--allow-read {at}=<dir> (or --allow-write to let it change files)")
            }
            "std.system.Readers" | "std.os.Changes" => format!("--allow-read {at}=<dir>"),
            "std.process.Program" | "std.system.Program" | "std.os.Sessions" => {
                format!("--allow-program {at}=<full path of the program>")
            }
            "std.project.Project" => format!("--allow-project {at}=<dir>"),
            "std.os.Environment" => format!("--allow-env {at}=<name>,<name>"),
            "std.cli.Terminal" | "std.system.Console" if console => {
                format!("--allow-console {at}")
            }
            _ => return None,
        })
    };
    let options: Vec<_> = rt
        .missing_needs(id)
        .into_iter()
        .filter_map(option)
        .collect();
    match options.is_empty() {
        true => String::new(),
        false => format!("; to allow it, add {}", options.join(" and ")),
    }
}

/// 要用到模型工具时说一声：这个镜像没有记下自己的工具说明，核对不了。同一个镜像只说一次。
/// `--control` 不说：`x run` 靠它运行，在 `x build`、`x run` 写入摘要之前，每次运行都会多出这一行。
fn note_unrecorded(info: &ImageInfo) {
    static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    if info.tool_pairing == ToolPairing::Unrecorded
        && SAID.lock().unwrap().insert(info.digest.clone())
    {
        eprintln!(
            "hint: {} has no digest of its tool description, so it is not known whether {} is from the same build",
            info.strand,
            info.tool_document_path().display()
        );
    }
}

/// 替换别的线的请求要更多权限。这时命令正停在发起请求的调用上，所以看它后面写了什么。
fn decide(approval: Approval, actions: &Mutex<VecDeque<Action>>) {
    let upgrade = approval.upgrade();
    let what = match upgrade.members.is_empty() {
        true => "insert or retire",
        false => "replace",
    };
    eprintln!("{what} request {} from {}", upgrade.request, upgrade.name);
    let effects = |i: &ImageInfo| Tools::effects(i.tool_document.as_deref().unwrap_or_default());
    let unusable = |i: &ImageInfo| {
        if let Some(reason) = i.tool_document_error() {
            eprintln!("    cannot use its model tools: {reason}");
        }
    };
    for (member, (old, new)) in upgrade.members.iter().zip(approval.images()) {
        eprintln!("  replace {} {}", member.key, member.name);
        eprintln!(
            "    old image {}\n    new image {}",
            member.before, member.after
        );
        for added in &member.added {
            eprintln!("    new permission: {added}");
        }
        unusable(new);
        let known = effects(old);
        for (tool, list) in effects(new) {
            let more = |e: &&String| !known.get(&tool).is_some_and(|k| k.contains(e));
            let more: Vec<_> = list.iter().filter(more).map(String::as_str).collect();
            if !more.is_empty() {
                eprintln!(
                    "    for reference: tool {tool} now also uses {}",
                    more.join(", ")
                );
            }
        }
    }
    for (line, image) in upgrade.inserted.iter().zip(approval.inserted()) {
        eprintln!("  insert {}\n    image {}", line.name, line.image);
        for added in &line.added {
            eprintln!("    permission: {added}");
        }
        unusable(image);
        for (tool, list) in effects(image) {
            if !list.is_empty() {
                let list: Vec<_> = list.into_iter().collect();
                eprintln!("    for reference: tool {tool} uses {}", list.join(", "));
            }
        }
    }
    for line in &upgrade.removed {
        eprintln!("  remove {}", line.name);
    }
    let request = upgrade.request;
    let mut actions = actions.lock().unwrap();
    let agreed = match actions.front() {
        Some(Action::Decide(id, agreed)) if *id == request => *agreed,
        _ => {
            eprintln!("  no --approve {request} follows, so the request is refused");
            approval.reject();
            return;
        }
    };
    actions.pop_front();
    eprintln!("  {}", if agreed { "approved" } else { "refused" });
    if agreed {
        approval.approve();
    } else {
        approval.reject();
    }
}

fn call(rt: &Runtime, id: StrandId, name: &str, value: Option<i64>) -> Result<i64, String> {
    let info = rt
        .image_info(id)
        .ok_or("this strand has no v5/v6 tool table")?;
    let sig = info
        .tools
        .get(name)
        .ok_or_else(|| format!("undeclared tool {name}"))?;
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
        _ => {
            return Err(format!(
            "the argument does not match, or --call does not support this signature: {name}{sig}"
        ))
        }
    };
    // 仅允许上述两个无指针的完整签名。Win64 单个 I64 参数和结果各占 8 字节。
    let output = unsafe { rt.invoke_tool_v5(id, name, args, 8) }?;
    Ok(i64::from_le_bytes(
        output
            .bytes()
            .try_into()
            .map_err(|_| "invalid result length")?,
    ))
}

/// `--control` 时别的操作都从标准输入来。
fn control_options(
    actions: Vec<Action>,
    wait: Option<Duration>,
    bind: std::collections::BTreeMap<String, String>,
    saves: bool,
) -> Result<control::Options, String> {
    let mut options = control::Options {
        images: vec![],
        keeps: vec![],
        serve: None,
        wait,
        draft_ttl: None,
        saves,
    };
    for action in actions {
        match action {
            Action::Weave(image) => options.images.push(image),
            Action::Keep(i, tool, json) => options.keeps.push((i, tool, json)),
            Action::Serve(None) => options.serve = Some(bind.clone()),
            Action::DraftTimeout(ttl) => options.draft_ttl = Some(ttl),
            _ => return Err(
                "only --keep-tool, --serve and --draft-ms can come after --control; send other commands on standard input"
                    .into(),
            ),
        }
    }
    if options.serve.is_none() && !bind.is_empty() {
        return Err("--listen needs --serve".into());
    }
    Ok(options)
}

fn run(
    actions: Vec<Action>,
    config: Config,
    inside: Vec<start::Woven>,
) -> Result<ExitCode, String> {
    let read_env = |key: &str| -> Result<Vec<u8>, String> {
        let file = env::var_os(key).ok_or_else(|| format!("set {key} to the path of a file"))?;
        std::fs::read(file).map_err(|e| format!("cannot read {key}: {e}"))
    };
    let token = || -> Result<[u8; 32], String> {
        read_env("X_RPC_TOKEN_FILE")?
            .try_into()
            .map_err(|_| "an RPC token needs 32 raw bytes".into())
    };
    let mut servers = Vec::new();
    let mut connected = false;
    let wait = config.wait.unwrap_or_default();
    let mut rt = if config.virtual_time {
        Runtime::for_test()?
    } else {
        Runtime::new()?
    };
    if let Some(bytes) = config.memory {
        rt.limit_memory(bytes);
    }
    for pattern in config.allow {
        rt.allow_net(&pattern)?;
    }
    for (strand, key) in config.keys {
        rt.allow_key(&strand, &key)?;
    }
    if let Some(group) = config.group {
        rt.use_keys(x_keys::Keys::open(&group)?);
    }
    // 会建好放镜像的目录，所以在放行换线的目录之前。
    for (strand, key, dir) in config.projects {
        let mut project = x_runtime::Project::new(&dir);
        if let Some(dir) = &config.images {
            project = project.images(dir);
        }
        if let Some(x) = &config.x {
            project = project.tool(x);
        }
        rt.allow_project(&strand, &key, project)?;
    }
    for (strand, key, allow) in config.given {
        rt.allow(&strand, &key, allow, false, Duration::ZERO)?;
    }
    let stdio = (config.start.is_some() || !config.consoles.is_empty())
        .then(|| Stdio::new(config.start.is_some()));
    for (strand, key) in config.consoles {
        let allow = Allow::Stdio(stdio.clone().unwrap());
        rt.allow(&strand, &key, allow, false, Duration::ZERO)?;
    }
    for (strand, key, names) in config.environments {
        let given = config.start.iter().flat_map(|(_, _, args)| args);
        let startup = Startup {
            args: given.map(OsString::from).collect(),
            cwd: env::current_dir()
                .map_err(|e| format!("cannot find the current directory: {e}"))?,
        };
        let variables = names.into_iter().map(|n| (env::var_os(&n), n));
        let allow = Allow::Environment(Environment {
            startup: Some(startup),
            variables: variables.map(|(value, name)| (name, value)).collect(),
            ..Default::default()
        });
        rt.allow(&strand, &key, allow, false, Duration::ZERO)
            .map_err(|e| format!("--allow-env {strand}.{key}: {e}"))?;
    }
    for dir in config.reweave {
        rt.allow_reweave(&dir)?;
    }
    for (strand, key, dir) in config.manage {
        rt.allow_manage(&strand, &key, &dir)?;
    }
    for (strand, dir) in config.insert {
        rt.allow_insert(&strand, &dir)?;
    }
    if let Some(file) = &config.versions {
        rt.remember_versions(file)?;
    }
    if let Some(dir) = &config.state {
        rt.save_to(dir)?;
    }
    rt.provide_basics();
    if let Some((slot, tool, args)) = config.start {
        let images = actions.into_iter().filter_map(|a| match a {
            Action::Weave(image) => Some(start::Woven::File(image)),
            _ => None,
        });
        let options = start::Options {
            images: inside.into_iter().chain(images).collect(),
            slot,
            tool,
            args,
            wait: config.wait,
            bind: config.bind,
        };
        return start::run(rt, &stdio.unwrap(), options);
    }
    if config.control {
        let options = control_options(actions, config.wait, config.bind, config.state.is_some())?;
        let console = Arc::new(control::Console::default());
        let asked = console.clone();
        rt.approve_with(move |approval| asked.ask(approval));
        return control::run(Arc::new(rt), &console, options).map(|()| ExitCode::SUCCESS);
    }
    // JSON 目录可以直接交给解析器。保留旧命令的事件输出约定。
    let json_mode = actions
        .iter()
        .any(|a| matches!(a, Action::ToolsJson | Action::Json(..)));
    let actions = Arc::new(Mutex::new(VecDeque::from(actions)));
    let pending = actions.clone();
    rt.approve_with(move |approval| decide(approval, &pending));
    let rt = Arc::new(rt);
    let mut slots: Vec<Option<(PathBuf, StrandId)>> = Vec::new();
    let mut drafts = std::collections::BTreeMap::new();
    let mut residents: Vec<Resident> = Vec::new();
    // 标准输出一直由本线程占着，常驻工具的消息先交过来。
    let (notices, inbox) = std::sync::mpsc::channel::<String>();
    let mut ttl = None;
    // 不一直占着：放行了终端时，线也要写。
    let mut output = io::stdout();
    let mut leaked = false;
    let mut broken = std::collections::BTreeSet::new();
    let mut rolled = Vec::new();
    let mut report = |output: &mut dyn Write| -> Result<(), String> {
        // 线写的先送出去，和下面的事件才不会颠倒。
        if let Some(stdio) = &stdio {
            stdio.finish(|| false)?;
        }
        for line in inbox.try_iter() {
            writeln!(output, "{line}").map_err(|e| e.to_string())?;
        }
        for event in rt.take_events() {
            match &event {
                Event::Failed { id, .. } | Event::Fault { id, .. } => {
                    broken.insert(*id);
                }
                // 上次的版本没起来，已经改用启动参数给的镜像。
                Event::Resumed {
                    failed: Some(id), ..
                } => {
                    broken.remove(id);
                }
                Event::RolledBack { members } => rolled.clone_from(members),
                // 线换掉自己没有成功，但已经退回旧版本，不算这次运行的故障。
                // 编号没变时只是预检没通过，和前面退回的事务无关。
                Event::Rewoven {
                    old,
                    id,
                    error: Some(_),
                    ..
                } if old != id => broken.retain(|id| !rolled.contains(id)),
                // 主控线替换、插入别的线失败、已经退回，同样不算。
                Event::Replaced {
                    upgrade,
                    error: Some(_),
                } if upgrade.members.iter().any(|m| m.old != m.id)
                    || upgrade.inserted.iter().any(|i| i.id.is_some())
                    || upgrade.removed.iter().any(|r| r.id != Some(r.old)) =>
                {
                    broken.retain(|id| !rolled.contains(id))
                }
                Event::Removed {
                    unmapped: Some(false),
                    ..
                } => leaked = true,
                _ => {}
            }
            if json_mode {
                writeln!(io::stderr().lock(), "{event:?}")
            } else {
                writeln!(output, "{event:?}")
            }
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    // 线换掉自己以后编号会变，每次使用前都查现在的编号。
    let now = |id: StrandId| rt.current(id).unwrap_or(id);
    // 除了挂起的激活，还等这根线要用的共享区由别的程序创建出来。
    let ready = |rt: &Runtime, id: StrandId| !rt.has_pending() && !rt.awaits_membrane(now(id));
    // 编号在执行前已检查。允许消费方先到，所有操作完成后再判断剩余线的状态。
    let result = (|| {
        loop {
            let next = actions.lock().unwrap().pop_front();
            let Some(action) = next else { break };
            match action {
                Action::Rpc(export, i, key, addr) => {
                    let id = now(slots[i].as_ref().unwrap().1);
                    if export {
                        let security = if config.loopback {
                            x_runtime::ServerSecurity::Loopback
                        } else {
                            x_runtime::ServerSecurity::tls(
                                &read_env("X_RPC_P12_FILE")?,
                                &env::var("X_RPC_P12_PASSWORD").unwrap_or_default(),
                                token()?,
                            )?
                        };
                        let listener = rt.export_remote(id, &key, addr, security)?;
                        writeln!(io::stderr(), "RPC {key} {}", listener.addr)
                            .map_err(|e| e.to_string())?;
                        servers.push(listener);
                    } else {
                        let security = if config.loopback {
                            x_runtime::ClientSecurity::Loopback
                        } else {
                            let ca = env::var_os("X_RPC_CA_FILE")
                                .map(|_| read_env("X_RPC_CA_FILE"))
                                .transpose()?;
                            x_runtime::ClientSecurity::tls(
                                env::var("X_RPC_SERVER_NAME")
                                    .map_err(|_| "set X_RPC_SERVER_NAME")?,
                                ca.as_deref(),
                                token()?,
                            )?
                        };
                        rt.connect_remote(id, &key, addr, security)?;
                        connected = true;
                    }
                }
                Action::Serve(duration) => {
                    if !rt.run_until(wait, |r| !r.has_pending()) {
                        return Err("timed out before listening started".into());
                    }
                    if (servers.is_empty() && !connected && residents.is_empty())
                        || !config.bind.is_empty()
                        || slots.iter().flatten().any(|(_, id)| {
                            rt.image_info(now(*id))
                                .is_some_and(|m| !m.listens.is_empty())
                        })
                    {
                        rt.start_http(&config.bind)?;
                    }
                    let end = duration.map(|d| std::time::Instant::now() + d);
                    let left = || match end {
                        Some(end) => end.saturating_duration_since(std::time::Instant::now()),
                        None if !residents.is_empty()
                            && residents.iter().all(Resident::finished) =>
                        {
                            Duration::ZERO
                        }
                        None => Duration::MAX,
                    };
                    while !left().is_zero() {
                        rt.settle();
                        report(&mut output)?;
                        std::thread::sleep(left().min(Duration::from_millis(5)));
                    }
                }
                Action::Keep(i, name, json) => {
                    let id = slots[i].as_ref().unwrap().1;
                    rt.image_info(now(id)).iter().for_each(note_unrecorded);
                    let label = format!("{}.{name}", i + 1);
                    let notices = notices.clone();
                    let notify = move |notice| {
                        let _ = notices.send(match notice {
                            Notice::Returned(v) => format!("{label} = {v}"),
                            Notice::Interrupted => format!("{label} was interrupted and starts again when the strand is active"),
                            Notice::Failed(e, pause) => {
                                format!("{label} failed and starts again in {pause:?}: {e}")
                            }
                            Notice::Gone => format!("the strand of {label} was removed"),
                        });
                    };
                    residents.push(Resident::start(rt.clone(), id, name, json, notify)?);
                }
                Action::Weave(path) => {
                    let id = rt.weave(&path)?;
                    slots.push(Some((path, id)));
                    let rest = actions.lock().unwrap();
                    if !rest.iter().any(|a| matches!(a, Action::Weave(_))) {
                        rt.weave_inserted();
                        for (strand, why) in rt.unused_allowed(true) {
                            eprintln!("{strand}: {why}");
                        }
                    }
                }
                Action::Remove(i) => rt.unweave(now(slots[i].take().unwrap().1)),
                Action::Replace(i, path) => {
                    let id = rt.reweave(now(slots[i].as_ref().unwrap().1), &path)?;
                    slots[i] = Some((path, id));
                }
                Action::Tools => {
                    for (i, slot) in slots.iter().enumerate() {
                        if let Some(info) =
                            slot.as_ref().and_then(|(_, id)| rt.image_info(now(*id)))
                        {
                            for (name, sig) in info.tools {
                                writeln!(output, "{}.{name}{sig}", i + 1)
                                    .map_err(|e| e.to_string())?;
                            }
                        }
                    }
                }
                Action::DraftTimeout(timeout) => ttl = Some(timeout),
                Action::ToolsJson => {
                    if !rt.run_until(wait, |rt| !rt.has_pending()) {
                        return Err("timed out before listing the tools".into());
                    }
                    let mut docs = vec![];
                    let mut unusable = vec![];
                    for (i, slot) in slots.iter().enumerate() {
                        if let Some((_, id)) = slot {
                            let id = now(*id);
                            let Some(info) = rt.image_info(id).filter(|i| !i.tools.is_empty())
                            else {
                                continue;
                            };
                            if let Some(reason) = info.tool_document_error() {
                                unusable.push(format!(
                                    "cannot use the model tools of strand {}: {reason}",
                                    i + 1
                                ));
                                continue;
                            }
                            note_unrecorded(&info);
                            match Tools::bind(&rt, id) {
                                Ok(t) => docs.push(t.document().to_string()),
                                Err(e) => {
                                    eprintln!("skipped the model tools of strand {}: {e}", i + 1)
                                }
                            }
                        }
                    }
                    writeln!(output, "{{\"strands\":[{}]}}", docs.join(","))
                        .map_err(|e| e.to_string())?;
                    if !unusable.is_empty() {
                        return Err(unusable.join("\n"));
                    }
                }
                Action::Json(i, name, input) => {
                    let id = slots[i].as_ref().unwrap().1;
                    if !rt.run_until(wait, |rt| ready(rt, id)) {
                        return Err(format!("timed out before calling {}.{name}", i + 1));
                    }
                    let id = now(id);
                    rt.image_info(id).iter().for_each(note_unrecorded);
                    let tools = Tools::bind(&rt, id)?;
                    match tools.call(&name, &input, ttl)? {
                        Response::Value(v) => writeln!(output, "{}.{name} = {v}", i + 1),
                        Response::Draft(draft) => {
                            let id = draft.id();
                            let line =
                                writeln!(output, "{}.{name} draft {id} = {}", i + 1, draft.value());
                            drafts.insert(id, draft);
                            line
                        }
                    }
                    .map_err(|e| e.to_string())?;
                }
                Action::Decide(id, approve) => {
                    let draft = drafts.remove(&id).ok_or_else(|| {
                        format!(
                            "draft or replace request {id} does not exist or was already handled"
                        )
                    })?;
                    if approve {
                        if !rt.run_until(wait, |rt| !rt.has_pending()) {
                            return Err("timed out before submitting".into());
                        }
                        draft.permit()?.commit()?;
                        writeln!(output, "draft {id} committed")
                    } else {
                        draft.discard();
                        writeln!(output, "draft {id} discarded")
                    }
                    .map_err(|e| e.to_string())?;
                }
                Action::Call(i, name, arg) => {
                    // v5 的 during 挂起时仍持有队列执行权。编排线程不能在这里
                    // 阻塞等自己之后才会处理的唤醒，依赖端口也可能处于这种状态。
                    let id = slots[i].as_ref().unwrap().1;
                    if !rt.run_until(wait, |rt| ready(rt, id)) {
                        return Err(format!("timed out before calling {}.{name}", i + 1));
                    }
                    let id = now(id);
                    if rt.state(id) != Some(State::Active) {
                        return Err(format!("strand {} is not active yet", i + 1));
                    }
                    let v = call(&rt, id, &name, arg)?;
                    report(&mut output)?;
                    writeln!(output, "{}.{name} = {v}", i + 1).map_err(|e| e.to_string())?;
                }
            }
            report(&mut output)?;
        }
        let settled = rt.run_until(wait, |rt| {
            slots.iter().flatten().all(|(_, id)| ready(rt, *id)) && !rt.has_pending()
        });
        report(&mut output)?;
        for (path, id) in slots.iter().flatten() {
            match rt.state(now(*id)) {
                Some(State::Active) => continue,
                Some(State::Inactive) => {
                    let missing = rt.missing(now(*id)).join(", ");
                    let hint = hints(&rt, now(*id), true);
                    return Err(format!(
                        "{} still waits for dependency {missing}{hint}",
                        path.display()
                    ));
                }
                Some(State::Loading) => {
                    return Err(format!("{} still waits to be woken", path.display()))
                }
                _ => return Err(format!("{} was not activated", path.display())),
            }
        }
        if !settled {
            return Err(
                "a conditional block, an action at a quiet point or a replacement is still waiting"
                    .into(),
            );
        }
        Ok(())
    })();
    residents.iter().for_each(Resident::stop);
    rt.unweave_all();
    residents.clear();
    let saved = rt.flush();
    report(&mut output)?;
    if let Some(stdio) = &stdio {
        stdio.restore();
    }
    result?;
    saved?;
    if leaked || !broken.is_empty() {
        return Err("a strand broke or an image could not be unmapped during the run".into());
    }
    Ok(ExitCode::SUCCESS)
}
