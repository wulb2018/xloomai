//! 按命令行顺序操作可信镜像，退出前统一拆出。`--control` 时一直运行，从标准输入收命令。
mod control;
mod keys;
use std::collections::{BTreeSet, VecDeque};
use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use x_agent::{Notice, Resident, Response, Tools};
use x_runtime::{Allow, Approval, Event, ImageInfo, Runtime, State, StrandId, ToolPairing};

const USAGE: &str = "用法：xhost [--virtual-time] [--wait-ms 毫秒] <线.xs> ... [操作 ...]
      xhost key ...           存、列出、删除由宿主保管的 key，见 xhost key --help
      xhost --version         版本号
按出现顺序织入可信的 x64 镜像，编号从 1 开始。操作可以和镜像交错。
  --allow-net 模式        在镜像授权内放行，可重复，默认拒绝出站
  --allow-key 线全名=名字   允许这根线用由宿主保管的 key，可重复，默认不允许。先用 xhost key set 存
  --key-group 组名         从哪一组读 key，默认 xloom
  --allow-reweave 目录     允许线换成这个目录里的镜像，可重复，默认不允许
  --allow-manage 线全名.键=目录  允许这根线把提供该依赖的线换成目录里的镜像，可重复，默认不允许
  --allow-insert 线全名=目录  允许这根线插入目录里的镜像，拆掉它自己插入的，可重复，默认不允许
  --allow-project 线全名.键=项目目录  允许这根线通过该依赖改项目里的源码，并检查、测试、编译，可重复，默认不允许
  --allow-read 线全名.键=文件夹   允许通过 std.fs.Folder@1、std.system.Folder@1 或 std.system.Readers@1 读取，可重复，默认不允许
  --allow-write 线全名.键=文件夹  同上，Folder 还能写，Readers 仍只读。名字以点开头的，和 --state、--versions 用的，照样不给
  --allow-program 线全名.键=程序的完整路径  允许这根线通过该依赖（std.process.Program@1 或 std.system.Program@1）运行这个程序，
                          可重复，默认不允许。运行的程序有你自己的权限，宿主管不到它做什么
  --project-images 目录    编译出来的镜像放在哪里，默认是项目目录下的 build。要换上它们，
                          还要用 --allow-manage 或 --allow-reweave 放行这个目录
  --x 路径                 检查和编译项目用的 x，默认和 xhost 放在一起
  --listen 原地址=地址     重新指定镜像的监听地址
  --rpc-export 编号.give=地址  导出 remote 接口，配合 --serve-ms
  --rpc-connect 编号.need=地址  为该依赖安装代理
  --rpc-loopback          仅用于本机回环调试，放在镜像前；默认使用 TLS
  --serve-ms 毫秒         启动监听并服务一段时间，随后继续处理命令
  --serve                 同上，一直服务到常驻工具都自己返回。没有常驻工具时不会停
  --keep-tool 编号.工具[=JSON]  常驻工具：线激活着就让它运行，线停下或换了版本以后重新启动，
                          它自己返回才算结束。配合 --serve 或 --serve-ms
  --versions 文件         记下线换成了哪个镜像、插入了哪些线，下次启动时接着用
  --state 目录            把 keep 的数据存在这里，下次启动时接着用。一个目录同时只能给一个 xhost 用
  --virtual-time          用独立的虚拟时钟运行 v6 镜像，禁止访问外部膜
  --tools                 列出当前 ABI v5/v6 工具
  --call 编号.工具[=整数]  调用零参数或单 I64 参数、返回 I64 的普通工具
  --tools-json            列出已激活且工具说明与镜像相符的线。有线的说明缺少、或者和镜像不是同一次编译的，
                          照样列出其余的，最后以非 0 退出
  --call-json 编号.工具=JSON  按工具说明调用，预览工具只生成草稿
  --draft-ms 毫秒         后续草稿的有效期，默认保留到命令结束
  --approve 草稿号        许可并提交指定草稿一次
  --discard 草稿号        放弃指定草稿
                          替换、插入别的线的请求要更多权限时，也用这两个选项答复，写在发起请求的调用后面，
                          编号是请求的序号，从 1 开始。没有写就按不同意处理
  --remove 编号            拆出该线，其他编号保持原样
  --replace 编号 线.xs     事务式换线，沿用编号。线换掉自己以后编号也不变
  --control               一直运行，从标准输入收命令，标准输出只写回答和事件，都是一行一个 JSON，
                          给 IDE 用。写在镜像前面，操作只能再写 --keep-tool、--serve、--draft-ms
每次调用前和退出前最多等待指定的毫秒数，默认 0，--control 时默认 10000。退出时拆出剩余的线。";

#[derive(Default)]
struct Config {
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
        return Err(format!("需要 .xs 镜像，收到 {}", path.display()));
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

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<(Config, Vec<Action>), String> {
    let mut actions = vec![];
    let mut config = Config::default();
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
            Some("--rpc-loopback") if actions.is_empty() => {
                config.loopback = true;
                continue;
            }
            Some(flag @ ("--rpc-export" | "--rpc-connect")) => {
                let raw = next()?;
                let (target, addr) = raw
                    .to_str()
                    .and_then(|s| s.split_once('='))
                    .ok_or("需要 编号.键=地址")?;
                let (slot, key) = target.split_once('.').ok_or("需要 编号.键")?;
                Action::Rpc(
                    flag == "--rpc-export",
                    index(slot)?,
                    key.to_owned(),
                    addr.parse().map_err(|_| "RPC 地址应为 IP:端口")?,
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
            Some("--wait-ms") if actions.is_empty() => {
                let ms = next()?
                    .to_string_lossy()
                    .parse::<u32>()
                    .map_err(|_| "--wait-ms 需要非负的 32 位整数")?;
                config.wait = Some(Duration::from_millis(ms.into()));
                continue;
            }
            Some("--allow-net") if actions.is_empty() => {
                config.allow.push(next()?.to_string_lossy().into_owned());
                continue;
            }
            Some("--allow-key") if actions.is_empty() => {
                let raw = next()?.to_string_lossy().into_owned();
                let (strand, key) = raw.split_once('=').ok_or("--allow-key 需要 线全名=名字")?;
                config.keys.push((strand.to_owned(), key.to_owned()));
                continue;
            }
            Some("--allow-insert") if actions.is_empty() => {
                let raw = next()?;
                let (strand, dir) = path_grant(&raw).ok_or("--allow-insert 需要 线全名=目录")?;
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
                            "程序的完整路径"
                        } else {
                            "目录"
                        };
                        format!("{flag} 需要 线全名.键={what}")
                    })?;
                let (strand, key, dir) = (strand.to_owned(), key.to_owned(), dir.into());
                match flag {
                    "--allow-manage" => config.manage.push((strand, key, dir)),
                    "--allow-project" => config.projects.push((strand, key, dir)),
                    _ => {
                        if config.given.iter().any(|g| g.0 == strand && g.1 == key) {
                            return Err(format!("{strand}.{key} 放行了两次"));
                        }
                        let allow = match flag {
                            "--allow-program" => Allow::Program(dir),
                            _ => Allow::Folder {
                                dir,
                                can_write: flag == "--allow-write",
                            },
                        };
                        config.given.push((strand, key, allow));
                    }
                }
                continue;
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
                    .ok_or("--listen 需要 原地址=地址")?;
                if config.bind.insert(from.to_owned(), to.to_owned()).is_some() {
                    return Err("监听地址覆盖重复".into());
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
                    .map_err(|_| "--serve-ms 需要毫秒数")?
                    .into(),
            ))),
            Some("--serve") => Action::Serve(None),
            Some("--keep-tool") => {
                let spec = next()?;
                let (slot, tail) = spec
                    .to_str()
                    .and_then(|s| s.split_once('.'))
                    .ok_or("--keep-tool 需要 编号.工具[=JSON]")?;
                let (name, json) = tail.split_once('=').unwrap_or((tail, "{}"));
                if name.is_empty() {
                    return Err("缺少工具名".into());
                }
                Action::Keep(index(slot)?, name.to_owned(), json.to_owned())
            }
            Some("--tools") => Action::Tools,
            Some("--tools-json") => Action::ToolsJson,
            Some("--draft-ms") => Action::DraftTimeout(Duration::from_millis(
                next()?
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| "草稿有效期无效")?,
            )),
            Some("--approve" | "--discard") => Action::Decide(
                next()?
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| "草稿号无效")?,
                arg == "--approve",
            ),
            Some("--call-json") => {
                let spec = next()?;
                let (slot, tail) = spec
                    .to_str()
                    .and_then(|s| s.split_once('.'))
                    .ok_or("需要 编号.工具=JSON")?;
                let (name, json) = tail
                    .split_once('=')
                    .filter(|(name, _)| !name.is_empty())
                    .ok_or("需要 工具名=JSON")?;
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
    if config.control && config.virtual_time {
        return Err("--control 不能和 --virtual-time 一起用".into());
    }
    if config.state.is_some() && config.virtual_time {
        return Err("--state 不能和 --virtual-time 一起用".into());
    }
    if live.is_empty() {
        return Err("缺少线镜像".into());
    }
    Ok((config, actions))
}

fn main() -> ExitCode {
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
                eprintln!("xhost：{e}");
                ExitCode::FAILURE
            }
            None => {
                eprintln!("{}", keys::USAGE);
                ExitCode::from(2)
            }
        };
    }
    let (config, actions) = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(actions, config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xhost：{e}");
            ExitCode::FAILURE
        }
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
            "提示：{} 没有记下工具说明的摘要，无法确认 {} 和它是同一次编译的",
            info.strand,
            info.tool_document_path().display()
        );
    }
}

/// 替换别的线的请求要更多权限。这时命令正停在发起请求的调用上，所以看它后面写了什么。
fn decide(approval: Approval, actions: &Mutex<VecDeque<Action>>) {
    let upgrade = approval.upgrade();
    let what = match upgrade.members.is_empty() {
        true => "装拆",
        false => "替换",
    };
    eprintln!("{what}请求 {}，由 {} 发起", upgrade.request, upgrade.name);
    let effects = |i: &ImageInfo| Tools::effects(i.tool_document.as_deref().unwrap_or_default());
    let unusable = |i: &ImageInfo| {
        if let Some(reason) = i.tool_document_error() {
            eprintln!("    模型工具不能用：{reason}");
        }
    };
    for (member, (old, new)) in upgrade.members.iter().zip(approval.images()) {
        eprintln!("  换掉 {} {}", member.key, member.name);
        eprintln!("    旧镜像 {}\n    新镜像 {}", member.before, member.after);
        for added in &member.added {
            eprintln!("    多要的权限：{added}");
        }
        unusable(new);
        let known = effects(old);
        for (tool, list) in effects(new) {
            let more = |e: &&String| !known.get(&tool).is_some_and(|k| k.contains(e));
            let more: Vec<_> = list.iter().filter(more).map(String::as_str).collect();
            if !more.is_empty() {
                eprintln!("    仅供参考：工具 {tool} 新增 {}", more.join("、"));
            }
        }
    }
    for (line, image) in upgrade.inserted.iter().zip(approval.inserted()) {
        eprintln!("  插入 {}\n    镜像 {}", line.name, line.image);
        for added in &line.added {
            eprintln!("    要的权限：{added}");
        }
        unusable(image);
        for (tool, list) in effects(image) {
            if !list.is_empty() {
                let list: Vec<_> = list.into_iter().collect();
                eprintln!("    仅供参考：工具 {tool} 会 {}", list.join("、"));
            }
        }
    }
    for line in &upgrade.removed {
        eprintln!("  拆出 {}", line.name);
    }
    let request = upgrade.request;
    let mut actions = actions.lock().unwrap();
    let agreed = match actions.front() {
        Some(Action::Decide(id, agreed)) if *id == request => *agreed,
        _ => {
            eprintln!("  后面没有 --approve {request}，按不同意处理");
            approval.reject();
            return;
        }
    };
    actions.pop_front();
    eprintln!("  {}", if agreed { "已同意" } else { "不同意" });
    if agreed {
        approval.approve();
    } else {
        approval.reject();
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
                "--control 后面的操作只能写 --keep-tool、--serve、--draft-ms，别的从标准输入发命令"
                    .into(),
            ),
        }
    }
    if options.serve.is_none() && !bind.is_empty() {
        return Err("--listen 要和 --serve 一起写".into());
    }
    Ok(options)
}

fn run(actions: Vec<Action>, config: Config) -> Result<(), String> {
    let read_env = |key: &str| -> Result<Vec<u8>, String> {
        let file = env::var_os(key).ok_or_else(|| format!("请用 {key} 指定文件"))?;
        std::fs::read(file).map_err(|e| format!("读取 {key} 失败，{e}"))
    };
    let token = || -> Result<[u8; 32], String> {
        read_env("X_RPC_TOKEN_FILE")?
            .try_into()
            .map_err(|_| "RPC 令牌需要 32 个原始字节".into())
    };
    let mut servers = Vec::new();
    let mut connected = false;
    let wait = config.wait.unwrap_or_default();
    let mut rt = if config.virtual_time {
        Runtime::for_test()?
    } else {
        Runtime::new()?
    };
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
    if config.control {
        let options = control_options(actions, config.wait, config.bind, config.state.is_some())?;
        let console = Arc::new(control::Console::default());
        let asked = console.clone();
        rt.approve_with(move |approval| asked.ask(approval));
        return control::run(Arc::new(rt), &console, options);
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
    let mut output = io::stdout().lock();
    let mut leaked = false;
    let mut broken = std::collections::BTreeSet::new();
    let mut rolled = Vec::new();
    let mut report = |output: &mut dyn Write| -> Result<(), String> {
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
                                    .map_err(|_| "需要 X_RPC_SERVER_NAME")?,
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
                        return Err("启动监听前等待超时".into());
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
                            Notice::Interrupted => format!("{label} 中断，等线激活后重新启动"),
                            Notice::Failed(e, pause) => {
                                format!("{label} 出错，{pause:?} 后重新启动：{e}")
                            }
                            Notice::Gone => format!("{label} 所在的线已经拆出"),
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
                            eprintln!("{strand}：{why}");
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
                        return Err("列出工具前等待超时".into());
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
                                unusable.push(format!("线 {} 的模型工具不能用，{reason}", i + 1));
                                continue;
                            }
                            note_unrecorded(&info);
                            match Tools::bind(&rt, id) {
                                Ok(t) => docs.push(t.document().to_string()),
                                Err(e) => eprintln!("跳过线 {} 的模型工具，{e}", i + 1),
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
                        return Err(format!("调用 {}.{name} 前等待超时", i + 1));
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
                    let draft = drafts
                        .remove(&id)
                        .ok_or_else(|| format!("不存在或已处理的草稿、替换请求 {id}"))?;
                    if approve {
                        if !rt.run_until(wait, |rt| !rt.has_pending()) {
                            return Err("提交前等待超时".into());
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
                        return Err(format!("调用 {}.{name} 前等待超时", i + 1));
                    }
                    let id = now(id);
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
        let settled = rt.run_until(wait, |rt| {
            slots.iter().flatten().all(|(_, id)| ready(rt, *id)) && !rt.has_pending()
        });
        report(&mut output)?;
        for (path, id) in slots.iter().flatten() {
            match rt.state(now(*id)) {
                Some(State::Active) => continue,
                Some(State::Inactive) => {
                    let missing = rt.missing(now(*id)).join("、");
                    return Err(format!("{} 仍在等待依赖 {missing}", path.display()));
                }
                Some(State::Loading) => return Err(format!("{} 仍在等待唤醒", path.display())),
                _ => return Err(format!("{} 未能生效", path.display())),
            }
        }
        if !settled {
            return Err("条件块、静止点动作或换线仍在等待".into());
        }
        Ok(())
    })();
    residents.iter().for_each(Resident::stop);
    rt.unweave_all();
    residents.clear();
    let saved = rt.flush();
    report(&mut output)?;
    result?;
    saved?;
    if leaked || !broken.is_empty() {
        return Err("运行期间发生故障或镜像未能解除映射".into());
    }
    Ok(())
}
