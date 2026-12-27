//! One private supervisor per explicit approval. No startup scan can launch a command.
use serde_json::{json, Value};
use std::{
    env,
    fs::{self, File},
    io::{Read, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use x_agent::{Response, Tools};
use x_files::objects::{Rights, Root};
use x_runtime::{Allow, JobPolicy, JobSupervisor, Runtime};
const NAME: &str = "recovery.Archive";
const WAIT: Duration = Duration::from_secs(5);
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn folder(p: &Path) -> Result<()> {
    let m = p.symlink_metadata()?;
    if !m.is_dir() || m.file_attributes() & 0x400 != 0 {
        return Err("任务目录无效".into());
    }
    Ok(())
}
fn read(path: &Path) -> Result<Value> {
    let m = path.symlink_metadata()?;
    if !m.is_file() || m.file_attributes() & 0x400 != 0 || m.len() > 2 << 20 {
        return Err("任务记录无效".into());
    }
    Ok(serde_json::from_reader(File::open(path)?.take(2 << 20))?)
}
fn publish(home: &Path, key: &str, value: &Value) -> Result<()> {
    let mut f = tempfile::NamedTempFile::new_in(home)?;
    serde_json::to_writer(&mut f, value)?;
    f.as_file().sync_all()?;
    f.persist_noclobber(home.join(key))?;
    Ok(())
}
fn location(id: &str) -> Result<PathBuf> {
    if id.len() != 17
        || !id.starts_with("task-")
        || !id[5..].bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err("无效任务号".into());
    }
    let root = crate::bridge::home().join("resident");
    folder(&root)?;
    let dir = root.join(id);
    folder(&dir)?;
    Ok(dir)
}
fn lock(home: &Path) -> std::io::Result<File> {
    File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(0x200000)
        .open(home.join("busy"))
}
fn lock_state(home: &Path) -> &'static str {
    match lock(home) {
        Ok(_) => "free",
        Err(e) if e.raw_os_error() == Some(32) => "held", // ERROR_SHARING_VIOLATION
        Err(_) => "unknown",
    }
}
pub fn list(owner: &Value) -> Result<Vec<Value>> {
    let root = crate::bridge::home().join("resident");
    fs::create_dir_all(&root)?;
    folder(&root)?;
    let mut rows = vec![];
    for entry in fs::read_dir(root)? {
        let id = entry?.file_name().to_string_lossy().into_owned();
        let Ok(home) = location(&id) else { continue };
        if read(&home.join("owner")).ok().as_ref() != Some(owner) {
            continue;
        }
        let lock_state = lock_state(&home);
        let notice = home.join("notice");
        let present = match notice.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            _ => true,
        };
        let failed = home.join("failed").try_exists()?;
        let body = if present && lock_state == "free" && !failed {
            read(&notice)
                .ok()
                .filter(|n| n["recipient"] == *owner)
                .map(|n| n.to_string())
                .filter(|s| s.len() <= 65536)
                .unwrap_or_default()
        } else {
            String::new()
        };
        rows.push(json!({
            "fact": {
                "task": id,
                "lock_state": lock_state,
                "notice": present,
                "failed": failed,
                "stopped": home.join("stop").try_exists()?,
            },
            "body": body,
        }));
    }
    Ok(rows)
}
pub fn check(op: &Value) -> Result<PathBuf> {
    let cmd = op["command"].as_str().ok_or("无效命令")?;
    if let Some(reason) = x_shell::refuse(cmd) {
        return Err(reason.into());
    }
    let dir = Path::new(op["folder"].as_str().ok_or("无效目录")?);
    if !dir.is_absolute() {
        return Err("常驻需要绝对工作目录".into());
    }
    folder(dir)?;
    Ok(dir.canonicalize()?)
}
pub fn start(owner: &Value, op: &Value, work: &Path) -> Result<String> {
    if check(op)? != work {
        return Err("工作目录已变更".into());
    }
    let root = crate::bridge::home().join("resident");
    fs::create_dir_all(&root)?;
    folder(&root)?;
    let _gate = lock(&root)?;
    let live = fs::read_dir(&root)?
        .flatten()
        .filter_map(|d| location(&d.file_name().to_string_lossy()).ok())
        .filter(|p| lock(p).is_err() || !p.join("journal").exists() && !p.join("failed").exists())
        .take(10)
        .count();
    if live >= 10 {
        return Err("已有十项常驻任务，请先检查状态".into());
    }
    let dir = tempfile::Builder::new()
        .prefix("task-")
        .rand_bytes(12)
        .tempdir_in(root)?;
    let id = dir.path().file_name().unwrap().to_str().unwrap().to_owned();
    let request = serde_json::to_vec(&json!({"id":id,"owner":owner,"op":op,"work":work}))?;
    if request.len() > 256 * 1024 {
        return Err("命令过长".into());
    }
    publish(dir.path(), "owner", owner)?;
    let mut child = Command::new(env::current_exe()?)
        .arg("--resident")
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let _home = dir.keep();
    child.stdin.take().unwrap().write_all(&request)?;
    Ok(id)
}
pub fn worker() -> Result<()> {
    let exe = env::current_exe()?;
    if crate::package::embedded(&exe) || exe.with_file_name("release.json").exists() {
        return Err("仅开发版支持".into());
    }
    let mut body = Vec::new();
    std::io::stdin()
        .take(256 * 1024 + 1)
        .read_to_end(&mut body)?;
    if body.len() > 256 * 1024 {
        return Err("请求过长".into());
    }
    let msg: Value = serde_json::from_slice(&body)?;
    let id = msg["id"].as_str().ok_or("缺少任务号")?;
    let home = location(id)?;
    let _guard = lock(&home)?;
    let owner = &msg["owner"];
    if owner.is_null() || read(&home.join("owner"))? != *owner {
        return Err("归属不符".into());
    }
    // Acquire the one-shot slot before writing *any* outcome, even a failure.
    // A second startup must not mark an already completed task as failed.
    let receipts = home.join("receipts");
    fs::create_dir(&receipts)?;
    let result = (|| -> Result<()> {
        let work = check(&msg["op"])?;
        if json!(work) != msg["work"] {
            return Err("目录已变更".into());
        }
        publish(&home, "work", &msg["work"])?;
        // Folder pins a canonical path. PowerShell 5.1 treats its '?' as a wildcard.
        // Read the actual process directory instead of interpolating user path text.
        let init = r#"[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
& { $d=[Environment]::CurrentDirectory
if ($d.StartsWith('\\?\UNC\')) { $d='\\'+$d.Substring(8) }
elseif ($d.StartsWith('\\?\')) { $d=$d.Substring(4) }
Set-Location -LiteralPath $d -ErrorAction Stop }
if (-not $?) { exit 1 }
"#;
        let command = format!("{init}{}", msg["op"]["command"].as_str().ok_or("无效命令")?);
        publish(
            &receipts,
            "intent.json",
            &json!({"version":2,"task":id,"operation":id,"args":[env::var("SystemRoot")?,"-NoLogo","-NoProfile","-NonInteractive","-Command",command],"directory_key":"work","timeout_ms":3600000}),
        )?;
        let archive = Archive::open(&home, id, owner, true)?;
        if home.join("stop").exists() {
            return Err("启动前停止".into());
        }
        archive.run(&home, owner)
    })();
    if let Err(e) = &result {
        publish(&home, "failed", &json!(e.to_string()))?;
    }
    result
}
struct Archive {
    strand: x_runtime::StrandId,
    rt: Runtime,
    lease: Value,
}
impl Archive {
    fn open(home: &Path, id: &str, owner: &Value, new: bool) -> Result<Self> {
        let receipts = home.join("receipts");
        folder(&receipts)?;
        let log = home.join("journal");
        let work: PathBuf = serde_json::from_value(read(&home.join("work"))?)?;
        // Windows PowerShell 5.1 fails during .NET startup with a verbatim executable path.
        let program = PathBuf::from(env::var_os("SystemRoot").ok_or("无系统目录")?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let policy = JobPolicy {
            caller: serde_json::to_vec(owner)?,
            supervisor: b"x-studio-v1".to_vec(),
            task: id.to_owned(),
            program,
            keys: vec!["SystemRoot".into()],
            directory: Some(("work".into(), work.clone())),
            supervised: true,
        };
        let mut rt = Runtime::new()?;
        let jobs = if new {
            fs::create_dir(&log)?;
            rt.save_to(&log.join("keep"))?;
            JobSupervisor::create(&log.join("jobs"), policy)?
        } else {
            folder(&log)?;
            rt.resume_from(&log.join("keep"))?;
            JobSupervisor::recover(&log.join("jobs"), policy)?
        };
        for (key, dir) in [("work", work), ("receipts", receipts.clone())] {
            rt.allow(
                NAME,
                key,
                Allow::Folder {
                    dir,
                    can_write: false,
                },
                false,
                WAIT,
            )?;
        }
        rt.allow_files(
            NAME,
            "files",
            Root::directory(
                &receipts,
                Rights {
                    write: true,
                    delete: true,
                    ..Default::default()
                },
            )?,
            WAIT,
        )?;
        rt.allow_supervisor(NAME, "supervisor", jobs, WAIT)?;
        let strand = rt.weave(&env::current_exe()?.with_file_name("recovery.Archive.xs"))?;
        if !rt.run_until(WAIT, |r| !r.has_pending())
            || rt.strand_name(strand).as_deref() != Some(NAME)
        {
            return Err("归档线未激活".into());
        }
        let mut archive = Self {
            strand,
            rt,
            lease: Value::Null,
        };
        archive.lease = archive.call("prepare", json!({"windows":true}))?["lease"].take();
        if archive.lease.is_null()
            || archive.call("route", json!({"expected":archive.lease,"recipient":owner}))? != true
        {
            return Err("归属已变化".into());
        }
        if new {
            archive.rt.save(WAIT)?;
        }
        Ok(archive)
    }
    fn call(&self, name: &str, args: Value) -> Result<Value> {
        let tools = Tools::bind(&self.rt, self.strand)?;
        let Response::Value(mut v) =
            tools.call_within(name, &args.to_string(), None, Some(WAIT))?
        else {
            return Err("无效归档响应".into());
        };
        if let Some(ok) = v.get_mut("ok") {
            return Ok(ok.take());
        }
        let evidence = &v["err"]["publish_failed"]["cause"]["evidence"];
        if name == "advance"
            && evidence["visible"] == true
            && evidence["file_synced"] == true
            && evidence["directory_synced"] == false
        {
            return Ok(json!("inspect"));
        }
        Err(v.to_string().into())
    }
    fn run(&self, home: &Path, owner: &Value) -> Result<()> {
        let key = json!({"expected":self.lease});
        if self.call("begin", key.clone())? != true {
            return Err("任务未启动".into());
        }
        let start = Instant::now();
        let mut stopping = false;
        let mut sequence = 0;
        loop {
            if start.elapsed() > Duration::from_secs(3660) {
                return Err("监督超时".into());
            }
            if !stopping && home.join("stop").exists() {
                self.call("cancel", key.clone())?;
                stopping = true;
            }
            let state = self.call("advance", json!({"windows":true}))?;
            match state.as_str() {
                Some("waiting") => thread::sleep(Duration::from_millis(150)),
                Some("ready") => break,
                _ if state == "inspect" || state.get("stored").is_some() => {
                    let snap = self.call("snapshot", json!({}))?;
                    let next = snap["progress"]["sequence"].as_u64().ok_or("缺少进度")?;
                    if next != sequence + 1 || snap["progress"]["lease"] != self.lease {
                        return Err("归档进度不连续".into());
                    }
                    sequence = next;
                }
                _ => return Err("终态待核实".into()),
            }
        }
        let notice = self.call(
            "take_notice",
            json!({"expected":self.lease,"recipient":owner}),
        )?["claimed"]["notice"]
            .take();
        if notice.is_null() {
            return Err("通知待核实".into());
        }
        self.rt.save(WAIT)?;
        publish(home, "notice", &notice)
    }
}

pub fn handle(
    id: &str,
    owner: &Value,
    action: &str,
    mut receive: impl FnMut(&Value) -> std::result::Result<(), String>,
) -> Result<(String, Option<Value>)> {
    let home = location(id)?;
    if read(&home.join("owner"))? != *owner {
        return Err("请切回原项目与模型".into());
    }
    if action == "/停止常驻" {
        if lock_state(&home) != "held"
            || home.join("notice").try_exists()?
            || home.join("failed").try_exists()?
        {
            return Err("未核实活动监督者，请核实任务状态".into());
        }
        if !home.join("stop").exists() {
            publish(&home, "stop", &json!(true))?
        }
        return Ok(("已请求停止，请用 /常驻任务 核对终态。".into(), None));
    }
    let _guard = lock(&home).map_err(|_| "任务仍在运行或归档，请稍后核对")?;
    if action == "/核实常驻" {
        // Only explicit local review may finish an interrupted archive. A notice
        // already on disk is evidence to compare, never a reason to change state.
        let path = home.join("notice");
        let before = match path.symlink_metadata() {
            Ok(_) => Some(read(&path)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let unknown = "未找到可复核的未交付终态。请核实任务记录，不要重跑。";
        let archive = Archive::open(&home, id, owner, false).map_err(|_| unknown)?;
        let key = json!({"expected":archive.lease,"recipient":owner});
        if before.is_none() && !home.join("failed").try_exists()? {
            let mut request = key.clone();
            request["windows"] = json!(true);
            archive
                .call("restore_notice", request)
                .map_err(|_| unknown)?;
            archive.rt.save(WAIT).map_err(|_| unknown)?;
        }
        let notice = archive.call("review_notice", key).map_err(|_| unknown)?;
        if notice["recipient"] != *owner || notice["result"]["lease"] != archive.lease {
            return Err(unknown.into());
        }
        let status = if let Some(previous) = before {
            if previous != notice {
                return Err("终态不一致，已保留原件。".into());
            }
            "终态一致"
        } else {
            publish(&home, "notice", &notice)?;
            "已补回终态"
        };
        if read(&path)? != notice {
            return Err(unknown.into());
        }
        return Ok((
            format!("{id} · {status}。未执行命令，未发送通知。可用 /常驻输出 查看。"),
            None,
        ));
    }
    let notice = read(&home.join("notice")).map_err(|_| "尚未核实终态，请勿重复执行")?;
    let archive = Archive::open(&home, id, owner, false)?;
    let output = match action {
        "/常驻输出" => true,
        "/接续常驻" => false,
        _ => return Err("无效请求".into()),
    };
    let view = archive.call(
        "inspect_notice",
        json!({"expected":archive.lease,"recipient":owner,"include_output":output}),
    )?;
    if notice != view["notice"] {
        return Err("任务记录不一致".into());
    }
    if output {
        let message = view["output"].as_str().ok_or("任务输出无效")?;
        return Ok((message.to_owned(), None));
    }
    receive(&notice)?;
    if archive.call("accept_notice", json!({"expected":notice}))? != true {
        return Err("接收回执不一致".into());
    }
    archive.rt.save(WAIT)?;
    Ok((String::new(), Some(notice)))
}
