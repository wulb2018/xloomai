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
    time::Duration,
};
use x_agent::{Response, Tools};
use x_files::objects::{Rights, Root};
use x_runtime::{Allow, JobPolicy, JobSupervisor, Runtime, StrandId};
const NAME: &str = "recovery.Archive";
const WAIT: Duration = Duration::from_secs(5);
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn folder(p: &Path) -> Result<()> {
    let m = p.symlink_metadata()?;
    if !m.is_dir() || m.file_attributes() & 0x400 != 0 {
        return Err(x_ide_text::t!("任务目录无效").into());
    }
    Ok(())
}
fn read(path: &Path) -> Result<Value> {
    let m = path.symlink_metadata()?;
    if !m.is_file() || m.file_attributes() & 0x400 != 0 || m.len() > 2 << 20 {
        return Err(x_ide_text::t!("任务记录无效").into());
    }
    Ok(serde_json::from_reader(File::open(path)?.take(2 << 20))?)
}
fn publish(home: &Path, key: &str, value: &Value) -> Result<()> {
    publish_bytes(home, key, &serde_json::to_vec(value)?)
}
fn publish_bytes(home: &Path, key: &str, data: &[u8]) -> Result<()> {
    let mut f = tempfile::NamedTempFile::new_in(home)?;
    f.write_all(data)?;
    f.as_file().sync_all()?;
    f.persist_noclobber(home.join(key))?;
    Ok(())
}
fn task_name(id: &str) -> bool {
    id.len() == 17 && id.starts_with("task-") && id[5..].bytes().all(|b| b.is_ascii_alphanumeric())
}
fn location(id: &str) -> Result<PathBuf> {
    if !task_name(id) {
        return Err(x_ide_text::t!("无效任务号").into());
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
    for child in fs::read_dir(root)? {
        let id = child?.file_name().to_string_lossy().into_owned();
        let Ok(home) = location(&id) else { continue };
        if read(&home.join("owner")).ok().as_ref() != Some(owner) {
            continue;
        }
        rows.push(entry(&home, &id, owner)?);
    }
    Ok(rows)
}
pub fn current(id: &str, owner: &Value) -> Result<Value> {
    let home = location(id)?;
    if read(&home.join("owner"))? != *owner {
        return Err(x_ide_text::t!("请切回原项目与模型").into());
    }
    entry(&home, id, owner)
}

// Only absence is permission to proceed. Even a dangling link is a stop request.
fn stop_requested(home: &Path) -> std::io::Result<bool> {
    match home.join("stop").symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn entry(home: &Path, id: &str, owner: &Value) -> Result<Value> {
    let lock_state = lock_state(home);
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
    Ok(json!({
        "fact": {
            "task": id,
            "lock_state": lock_state,
            "notice": present,
            "failed": failed,
            "stopped": stop_requested(home)?,
        },
        "body": body,
    }))
}

pub fn check(op: &Value) -> Result<PathBuf> {
    let cmd = op["command"].as_str().ok_or(x_ide_text::t!("无效命令"))?;
    if let Some(reason) = x_shell::refuse(cmd) {
        return Err(reason.into());
    }
    let dir = Path::new(op["folder"].as_str().ok_or(x_ide_text::t!("无效目录"))?);
    if !dir.is_absolute() {
        return Err(x_ide_text::t!("常驻需要绝对工作目录").into());
    }
    folder(dir)?;
    Ok(dir.canonicalize()?)
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Admission {
    fingerprint: String,
    message: String,
}

// Under the root lock, observe all owners, including newly allocated slots
// with no worker yet. A directory error must not silently free a slot.
fn admission(root: &Path, command: &str, id: &str) -> Result<Admission> {
    let (mut held, mut unknown, mut pending) = (0_i64, 0_i64, 0_i64);
    for child in fs::read_dir(root)? {
        let name = child?.file_name();
        let Some(name) = name.to_str().filter(|s| task_name(s)) else {
            continue;
        };
        let dir = root.join(name);
        if name == id {
            continue;
        }
        folder(&dir)?;
        match lock_state(&dir) {
            "held" => held += 1,
            "free" => {
                if !dir.join("journal").try_exists()? && !dir.join("failed").try_exists()? {
                    pending += 1;
                }
            }
            _ => unknown += 1,
        }
    }
    // This is an isolated call. No approval book, persistent state or grants.
    let mut rt = Runtime::new()?;
    let strand = activate(&mut rt, "recovery.Permissions")?;
    let reply = invoke(
        &rt,
        strand,
        "resident_admission",
        json!({
            "task":id,"command":command,"system_root":env::var("SystemRoot")?,
            "held":held,"unknown":unknown,"pending":pending,
        }),
    )?;
    Ok(serde_json::from_value(reply)?)
}

pub fn start(owner: &Value, op: &Value, work: &Path) -> Result<String> {
    if check(op)? != work {
        return Err(x_ide_text::t!("工作目录已变更").into());
    }
    let root = crate::bridge::home().join("resident");
    fs::create_dir_all(&root)?;
    folder(&root)?;
    let _gate = lock(&root)?;
    let dir = tempfile::Builder::new()
        .prefix("task-")
        .rand_bytes(12)
        .tempdir_in(&root)?;
    let id = dir.path().file_name().unwrap().to_str().unwrap().to_owned();
    let permit = admission(&root, op["command"].as_str().ok_or(x_ide_text::t!("无效命令"))?, &id)?;
    let request = serde_json::to_vec(&json!({
        "id":id,"owner":owner,"op":op,"work":work,"fingerprint":permit.fingerprint,
    }))?;
    if request.len() > 256 * 1024 {
        return Err(x_ide_text::t!("命令过长").into());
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
    Ok(permit.message)
}
pub fn worker() -> Result<()> {
    let exe = env::current_exe()?;
    if crate::package::embedded(&exe) || exe.with_file_name("release.json").exists() {
        return Err(x_ide_text::t!("仅开发版支持").into());
    }
    let mut body = Vec::new();
    std::io::stdin()
        .take(256 * 1024 + 1)
        .read_to_end(&mut body)?;
    if body.len() > 256 * 1024 {
        return Err(x_ide_text::t!("请求过长").into());
    }
    let msg: Value = serde_json::from_slice(&body)?;
    let id = msg["id"].as_str().ok_or(x_ide_text::t!("缺少任务号"))?;
    let home = location(id)?;
    let _guard = lock(&home)?;
    let owner = &msg["owner"];
    if owner.is_null() || read(&home.join("owner"))? != *owner {
        return Err(x_ide_text::t!("归属不符").into());
    }
    // Acquire the one-shot slot before writing *any* outcome, even a failure.
    // A second startup must not mark an already completed task as failed.
    let receipts = home.join("receipts");
    fs::create_dir(&receipts)?;
    let result = (|| -> Result<()> {
        let work = check(&msg["op"])?;
        if json!(work) != msg["work"] {
            return Err(x_ide_text::t!("目录已变更").into());
        }
        publish(&home, "work", &msg["work"])?;
        let archive = Archive::open(&home, id, owner, Some(&msg))?;
        archive.run(&home, owner)
    })();
    if let Err(e) = &result {
        publish(&home, "failed", &json!(e.to_string()))?;
    }
    result
}
fn activate(rt: &mut Runtime, name: &str) -> Result<StrandId> {
    let strand = rt.weave(&crate::language::image(&env::current_exe()?.with_file_name(""), &format!("{name}.xs")))?;
    if !rt.run_until(WAIT, |r| !r.has_pending()) || rt.strand_name(strand).as_deref() != Some(name)
    {
        return Err(x_ide_text::t!("常驻任务组件未激活").into());
    }
    Ok(strand)
}

fn invoke(rt: &Runtime, strand: StrandId, name: &str, args: Value) -> Result<Value> {
    let tools = Tools::bind(rt, strand)?;
    let Response::Value(mut v) = tools.call_within(name, &args.to_string(), None, Some(WAIT))?
    else {
        return Err(x_ide_text::t!("无效归档响应").into());
    };
    if let Some(ok) = v.get_mut("ok") {
        return Ok(ok.take());
    }
    if let Some(reason) = v["err"].as_str() {
        return Err(reason.to_owned().into());
    }
    Err(v.to_string().into())
}

struct Archive {
    strand: StrandId,
    rt: Runtime,
    lease: Value,
}
impl Archive {
    fn open(home: &Path, id: &str, owner: &Value, start: Option<&Value>) -> Result<Self> {
        let receipts = home.join("receipts");
        folder(&receipts)?;
        let log = home.join("journal");
        let work: PathBuf = serde_json::from_value(read(&home.join("work"))?)?;
        // Windows PowerShell 5.1 fails during .NET startup with a verbatim executable path.
        let program = PathBuf::from(env::var_os("SystemRoot").ok_or(x_ide_text::t!("无系统目录"))?)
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
        let jobs = if start.is_some() {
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
        let strand = activate(&mut rt, NAME)?;
        if let Some(msg) = start {
            let intent = invoke(
                &rt,
                strand,
                "desktop_intent",
                json!({
                    "task":id,"command":msg["op"]["command"],"system_root":env::var("SystemRoot")?,
                    "fingerprint":msg["fingerprint"],
                }),
            )?;
            // The X controller re-reads this exact plan before registration.
            let intent = intent.as_str().ok_or(x_ide_text::t!("常驻任务计划无效"))?;
            publish_bytes(&receipts, "intent.json", intent.as_bytes())?;
        }
        let lease = invoke(
            &rt,
            strand,
            "open_task",
            json!({"windows":true,"recipient":owner,"fresh":start.is_some()}),
        )?;
        if lease["task"] != id {
            return Err(x_ide_text::t!("任务登记已变化").into());
        }
        if start.is_some() {
            rt.save(WAIT)?;
        }
        Ok(Self { strand, rt, lease })
    }
    fn call(&self, name: &str, args: Value) -> Result<Value> {
        invoke(&self.rt, self.strand, name, args)
    }
    fn run(&self, home: &Path, owner: &Value) -> Result<()> {
        // A turn ends after one event or a bounded wait, releasing its temporary heap.
        // Only the marker fact crosses the boundary. The archive has no grant on the journal.
        let notice = loop {
            let reply = self.call("drive_task", json!({"stop":stop_requested(home)?}))?;
            if !reply.is_null() {
                break reply;
            }
        };
        if notice["recipient"] != *owner || notice["result"]["lease"] != self.lease {
            return Err(x_ide_text::t!("监督响应无效").into());
        }
        self.rt.save(WAIT)?;
        publish(home, "notice", &notice)
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum NoticeStep {
    ShowLocal {
        notice: Value,
        message: String,
    },
    PostMissing {
        notice: Value,
        message: String,
        checkpoint: bool,
    },
    SendResult {
        notice: Value,
    },
}

pub fn handle(
    id: &str,
    owner: &Value,
    action: &str,
    mut receive: impl FnMut(&Value) -> std::result::Result<(), String>,
) -> Result<(String, Option<Value>)> {
    let home = location(id)?;
    let _guard = if action == "stop" {
        None
    } else {
        Some(lock(&home).map_err(|_| x_ide_text::t!("任务仍在运行或归档，请稍后核对"))?)
    };
    if read(&home.join("owner"))? != *owner {
        return Err(x_ide_text::t!("请切回原项目与模型").into());
    }
    if action == "stop" {
        if lock_state(&home) != "held"
            || home.join("notice").try_exists()?
            || home.join("failed").try_exists()?
        {
            return Err(x_ide_text::t!("未核实活动监督者，请核实任务状态").into());
        }
        if !stop_requested(&home)? {
            publish(&home, "stop", &json!(true))?
        }
        return Ok((x_ide_text::t!("已请求停止，请用 /常驻任务 核对终态。").into(), None));
    }
    // Re-sample under the task lock. Keep the external record out of X: it
    // must match the independently recovered notice in full before delivery.
    let path = home.join("notice");
    let before = match path.symlink_metadata() {
        Ok(_) => Some(read(&path)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let failed = home.join("failed").try_exists()?;
    let reviewing = matches!(action, "restore" | "review");
    let unknown = x_ide_text::t!("未找到可复核的未交付终态。请核实任务记录，不要重跑。");
    let archive = Archive::open(&home, id, owner, None).map_err(|_| unknown)?;
    let step: NoticeStep = serde_json::from_value(
        archive
            .call(
                "desktop_notice",
                json!({
                    "expected":archive.lease, "recipient":owner, "action":action, "windows":true,
                    "present":before.is_some(), "failed":failed,
                }),
            )
            .map_err(|_| unknown)?,
    )?;
    let (notice, message, checkpoint) = match step {
        NoticeStep::ShowLocal { notice, message }
            if before.is_some() && (reviewing || (action == "output" && !failed)) =>
        {
            (notice, Some(message), false)
        }
        NoticeStep::PostMissing {
            notice,
            message,
            checkpoint,
        } if reviewing && before.is_none() && checkpoint == (action == "restore" && !failed) => {
            (notice, Some(message), checkpoint)
        }
        NoticeStep::SendResult { notice } if action == "resume" && before.is_some() && !failed => {
            (notice, None, false)
        }
        _ => return Err(unknown.into()),
    };
    if notice["recipient"] != *owner
        || notice["result"]["lease"] != archive.lease
        || read(&home.join("owner"))? != *owner
        || home.join("failed").try_exists()? != failed
    {
        return Err(unknown.into());
    }
    if let Some(original) = before {
        if original != notice {
            return Err(x_ide_text::t!("终态不一致，已保留原件。").into());
        }
    } else {
        if checkpoint {
            archive.rt.save(WAIT).map_err(|_| unknown)?;
        }
        publish(&home, "notice", &notice)?;
    }
    if read(&path)? != notice {
        return Err(unknown.into());
    }
    if let Some(text) = message {
        return Ok((text, None));
    }
    receive(&notice)?;
    if archive.call("accept_notice", json!({"expected":notice}))? != true {
        return Err(x_ide_text::t!("接收回执不一致").into());
    }
    archive.rt.save(WAIT)?;
    Ok((String::new(), Some(notice)))
}
