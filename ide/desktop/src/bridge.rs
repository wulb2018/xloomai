//! Desktop capabilities available only to the built-in document. No command lines,
//! arbitrary paths, scripts or raw xhost packets cross the web boundary.
mod document;
mod permissions;
mod probe;
use crate::{
    desktop::post,
    service::{Service, Vendor},
    voice,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use x_keys::{Keys, Secret};

type Result<T> = std::result::Result<T, String>;
fn why(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// Text messages cannot carry unpaired UTF-16 units. Check before any
// directory is created, and again at the native-to-text boundary.
fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "目录无法无损转换为文本。请改用可完整显示的安装和数据目录。".into())
}

pub fn check_locations() -> Result<()> {
    let exe = env::current_exe().map_err(why)?;
    path_text(&exe)?;
    path_text(&base())?;
    path_text(&home())?;
    Ok(())
}

#[derive(Deserialize)]
struct Installation {
    host: String,
    compiler: String,
    guide: String,
    studio: String,
    builder: String,
    timer: String,
    configuration: String,
}

impl Installation {
    fn resolve(settings: &mut Host, bin: &Path) -> Result<Self> {
        let reply = settings.settings("installed_paths", json!({"bin":path_text(bin)?}))?;
        if let Some(reason) = reply["err"].as_str() {
            return Err(reason.to_owned());
        }
        let paths: Self = serde_json::from_value(reply["ok"].clone()).map_err(why)?;
        // The bootstrap host only accepts its own package and known roles.
        // Never turn an arbitrary path from a controller into a new grant.
        for (actual, member) in [
            (&paths.host, "xhost.exe"),
            (&paths.compiler, "x.exe"),
            (&paths.guide, "guide"),
            (&paths.studio, "xide.Studio.xs"),
            (&paths.builder, "xide.StudioBuild.xs"),
            (&paths.timer, "xide.TimerView.xs"),
            (&paths.configuration, "controller.Configuration.xs"),
        ] {
            if Path::new(actual) != bin.join(member) {
                return Err(format!("安装目录与组件 {member} 不符，请检查桌面包。"));
            }
        }
        if crate::package::checking_boot() {
            let expected: Value = serde_json::from_reader(
                fs::File::open(bin.join("xide.Settings.tools.json")).map_err(why)?,
            )
            .map_err(why)?;
            settings.send(json!({"op":"tools","id":settings.query_id}))?;
            let actual = settings.response()?;
            if expected["strand"] != "xide.Settings"
                || expected["version"] != 1
                || !["begin_studio", "continue_studio", "cancel_studio"]
                    .iter()
                    .all(|name| {
                        expected["tools"]
                            .as_array()
                            .is_some_and(|tools| tools.iter().any(|tool| tool["name"] == *name))
                    })
                || actual["strands"] != json!([expected])
            {
                return Err("主控启动接口缺失或设置镜像与说明不匹配。".into());
            }
            paths.check_builder(bin)?;
            document::check_editor(bin)?;
        }
        Ok(paths)
    }

    fn build_args(&self, root: &Path) -> Result<Vec<String>> {
        Ok(vec![
            "--allow-write".into(),
            format!("xide.StudioBuild.workspace={}", path_text(root)?),
            "--allow-program".into(),
            format!("xide.StudioBuild.compiler={}", self.compiler),
            self.builder.clone(),
        ])
    }

    // The installation probe binds the real image without calling build.
    // Discard the isolated host before removing its empty workspace.
    fn check_builder(&self, bin: &Path) -> Result<()> {
        let expected: Value = serde_json::from_reader(
            fs::File::open(bin.join("xide.StudioBuild.tools.json")).map_err(why)?,
        )
        .map_err(why)?;
        if expected["strand"] != "xide.StudioBuild"
            || expected["version"] != 1
            || expected["tools"][0]["name"] != "build"
        {
            return Err("主控构建工具说明无效。".into());
        }
        let dir = tempfile::tempdir().map_err(why)?;
        let mut host = Host::start(bin, &self.build_args(dir.path())?)?;
        host.send(json!({"op":"tools","id":host.query_id}))?;
        let actual = host.response()?;
        if actual["strands"] != json!([expected]) {
            return Err("主控构建镜像与说明不匹配。".into());
        }
        Ok(())
    }
}

fn base() -> PathBuf {
    env::var_os("X_STUDIO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("USERPROFILE").unwrap()).join("xloom-studio"))
}

pub fn home() -> PathBuf {
    let root = base();
    if let Ok(exe) = env::current_exe() {
        if crate::package::embedded(&exe) || exe.with_file_name("release.json").is_file() {
            return root.join("installed").join(exe.file_stem().unwrap());
        }
    }
    root
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Selection {
    selected: String,
    profiles: BTreeMap<String, Vec<String>>,
}

fn default_pause() -> u64 {
    5
}
#[derive(Clone, Serialize, Deserialize)]
struct Profiles {
    #[serde(flatten)]
    chat: Selection,
    #[serde(default)]
    voice: Selection,
    #[serde(default = "default_pause")]
    pause: u64,
    #[serde(default)]
    custom: Vec<Vendor>,
    #[serde(default)]
    efforts: BTreeMap<String, String>,
}
fn empty_profiles() -> Result<Profiles> {
    serde_json::from_value(json!({"selected":"","profiles":{}})).map_err(why)
}

#[derive(Serialize, Deserialize)]
struct PublicationPlan {
    source: Option<String>,
    change: Value,
    proposed: Prepared,
}

#[derive(Serialize, Deserialize)]
struct Prepared {
    content: String,
    backup: bool,
    restart: bool,
}

struct Handshake {
    errors: Receiver<String>,
    deadline: Instant,
    active: bool,
}

struct Host {
    opening: Option<Handshake>,
    query_id: i32,
    child: Child,
    output: Receiver<Value>,
    private_image: Option<tempfile::TempDir>,
}

impl Host {
    fn start(bin: &Path, args: &[String]) -> Result<Self> {
        let mut host = Self::launch(bin, args)?;
        while !host.ready(true)? {}
        Ok(host)
    }

    fn launch(bin: &Path, args: &[String]) -> Result<Self> {
        let mut child = Command::new(bin.join("xhost.exe"))
            .arg("--control")
            .args(args)
            .current_dir(bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(0x08000000)
            .spawn()
            .map_err(why)?;
        let out = child.stdout.take().unwrap();
        let errors = child.stderr.take().unwrap();
        let (tx, output) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(out)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Ok(packet) = serde_json::from_str(&line) {
                    if tx.send(packet).is_err() {
                        break;
                    }
                }
            }
        });
        let (diagnostic, stderr) = mpsc::channel();
        thread::spawn(move || {
            let last = BufReader::new(errors)
                .lines()
                .map_while(std::result::Result::ok)
                .last()
                .unwrap_or_default();
            let _ = diagnostic.send(last);
        });
        Ok(Self {
            opening: Some(Handshake {
                errors: stderr,
                deadline: Instant::now() + Duration::from_secs(14),
                active: false,
            }),
            // Reserve 1 and 2 for asynchronous Studio replies and progress.
            query_id: 2,
            child,
            output,
            private_image: None,
        })
    }

    // Consume one event at a time. Progress events never extend the deadline.
    // The interactive Studio uses nonblocking polls so Stop can interrupt activation.
    fn ready(&mut self, wait: bool) -> Result<bool> {
        let Some(handshake) = self.opening.as_mut() else {
            return Ok(true);
        };
        let remaining = handshake.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("宿主启动超时".into());
        }
        let limit = if wait { remaining } else { Duration::ZERO };
        let event = match self.output.recv_timeout(limit) {
            Ok(v) => v,
            Err(mpsc::RecvTimeoutError::Timeout) if !wait => return Ok(false),
            Err(mpsc::RecvTimeoutError::Timeout) => return Err("宿主启动超时".into()),
            Err(_) => {
                // Do not join a stderr reader if a broken child only closed stdout.
                let last = handshake
                    .errors
                    .recv_timeout(Duration::from_millis(100))
                    .unwrap_or_default();
                return Err(format!("宿主没有启动。{last}"));
            }
        };
        match event["event"].as_str() {
            Some("active") => handshake.active = true,
            Some("fault") => return Err(event["reason"].as_str().unwrap_or("织入失败").into()),
            Some("ready") if handshake.active => {
                self.opening = None;
                return Ok(true);
            }
            Some("ready") => return Err("线未激活，请检查依赖和应用数据。".into()),
            _ => {}
        }
        Ok(false)
    }

    fn send(&mut self, op: Value) -> Result<()> {
        let pipe = self.child.stdin.as_mut().ok_or("宿主已关闭")?;
        // Avoid a pipe write for each quoted fragment in a large control packet.
        let mut packet = serde_json::to_vec(&op).map_err(why)?;
        packet.push(b'\n');
        pipe.write_all(&packet).map_err(why)
    }

    fn call(&mut self, id: i32, strand: &str, tool: &str, args: Value, timeout: u32) -> Result<()> {
        self.send(
            json!({"id":id,"op":"call","strand":strand,"tool":tool,"args":args,"limit_ms":timeout}),
        )
    }

    fn profile(&mut self, tool: &str, args: Value) -> Result<Value> {
        let mut reply = self.query("controller.Configuration", tool, args)?;
        if let Some(value) = reply.get_mut("ok") {
            return Ok(value.take());
        }
        Err(match reply["err"].as_str() {
            Some("damaged") => "请先备份并重建损坏的设置。",
            Some("invalid") => "设置内容无效，请核对厂商和模型。",
            Some("large") => "设置文件超出 1 MiB。",
            Some("stale") => "设置已更改或保存结果未确认，请重新打开 IDE。",
            _ => "无法核对设置，请重新打开 IDE。",
        }
        .into())
    }
    fn settings(&mut self, tool: &str, args: Value) -> Result<Value> {
        self.query("xide.Settings", tool, args)
    }

    fn query(&mut self, strand: &str, tool: &str, args: Value) -> Result<Value> {
        self.query_id = self.query_id.checked_add(1).ok_or("调用序号已用尽")?;
        self.call(self.query_id, strand, tool, args, 5000)?;
        self.response()
    }

    fn response(&mut self) -> Result<Value> {
        loop {
            let mut r = self
                .output
                .recv_timeout(Duration::from_secs(6))
                .map_err(why)?;
            if r["id"] == self.query_id {
                if let Some(e) = r["error"].as_str() {
                    return Err(e.into());
                }
                if r.get("error").is_some() {
                    return Err("宿主回复无效。".into());
                }
                return r
                    .get_mut("ok")
                    .map(Value::take)
                    .ok_or_else(|| "宿主没有返回结果。".into());
            }
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        if self.opening.is_some() {
            // No control request has been issued to this child yet.
            let _ = self.child.kill();
        }
        let end = Instant::now() + Duration::from_secs(6);
        while let Ok(None) = self.child.try_wait() {
            if Instant::now() >= end {
                let _ = self.child.kill();
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.wait();
    }
}

fn save(file: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, bytes).map_err(why)?;
    fs::rename(tmp, file).map_err(why)
}

// Only the built-in settings strand can describe provider requests. No keys or
// audio cross the control pipe. Do not hold the lock across network calls.
#[derive(Clone)]
pub(crate) struct Settings(std::sync::Arc<std::sync::Mutex<Host>>);
impl Settings {
    pub(crate) fn call(&self, tool: &str, args: Value) -> Result<Value> {
        self.0
            .lock()
            .map_err(|_| "设置进程不可用")?
            .settings(tool, args)
    }
}

#[derive(Deserialize)]
struct ModelPolicy {
    model: String,
    seconds: u64,
    chat_audio: bool,
    effort: String,
}

// Loaded once from the trusted Settings image. Never accept these bindings
// from a browser message, and never allow approval actions to alias each other.
#[derive(Deserialize, Serialize)]
struct DesktopCommands {
    clock: String,
    confirm: String,
    resident: String,
    release: String,
}
impl DesktopCommands {
    fn valid(&self) -> bool {
        let words = [&self.clock, &self.confirm, &self.resident, &self.release];
        words.iter().enumerate().all(|(i, word)| {
            word.starts_with('/')
                && (2..=64).contains(&word.len())
                && !word.contains(|c: char| c.is_whitespace() || c.is_control())
                && !words[..i].contains(word)
        })
    }
}

// Only these transports are available. The opaque route travels between
// two trusted images. It is never a method name or a value from the WebView.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DesktopInput {
    Launch,
    Timers,
    Turn { route: Value, exits: bool },
    Supervise { route: Value },
}

#[derive(Serialize, PartialEq)]
struct StudioOrigin {
    revision: i64,
    generation: String,
    model: String,
    provider: String,
    authority: String,
    keyed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum StudioOpening {
    Installed {
        serial: i64,
    },
    Assemble {
        serial: i64,
        timeout_ms: u32,
        message: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum StudioContinuation {
    ActivatePrivate { message: String },
    DeliverFirst { target: DesktopInput },
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct ResidentOffer {
    plan: String,
    owner: Value,
    operation: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum SupervisorRequest {
    Inspect { offer: ResidentOffer },
    Start { offer: ResidentOffer },
    Enumerate { owner: Value },
    Sample { owner: Value },
}

fn checked_reply<T: serde::de::DeserializeOwned>(mut reply: Value) -> Result<T> {
    if let Some(reason) = reply["err"].as_str() {
        return Err(reason.to_owned());
    }
    serde_json::from_value(reply["ok"].take()).map_err(why)
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum KeyAction {
    Untouched,
    VerifyBinding,
    Replace { restart: bool },
    Erase,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum ModelAction {
    Probe {
        policy: ModelPolicy,
        listing: bool,
        voice: bool,
    },
    Publish {
        change: Value,
        key: KeyAction,
    },
}

// Non-secret output from xide.Settings. Only the host can bind a destination or key.
#[derive(Deserialize)]
struct BoundService {
    service: Vendor,
    policy: ModelPolicy,
    link: Value,
}

// This host receives a new empty folder and the package-local compiler.
// No Studio state, project, key group or network grant is inherited.
struct PendingBuild {
    compiler: Host,
    request: Option<Value>,
    dir: tempfile::TempDir,
    image: String,
    deadline: Instant,
}

impl PendingBuild {
    fn poll(&mut self) -> Result<bool> {
        if Instant::now() >= self.deadline {
            return Err("编译主控超时，已停止，未发送请求。".into());
        }
        if !self.compiler.ready(false)? {
            return Ok(false);
        }
        if let Some(mut args) = self.request.take() {
            const SOURCES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
            args["sources"] = Value::Object(
                SOURCES
                    .iter()
                    .map(|&(name, source)| (name.to_owned(), Value::String(source.to_owned())))
                    .collect(),
            );
            let remaining = self
                .deadline
                .saturating_duration_since(Instant::now())
                .as_millis();
            if remaining == 0 {
                return Err("编译主控超时，已停止，未发送请求。".into());
            }
            self.compiler
                .call(1, "xide.StudioBuild", "build", args, remaining as u32)?;
            return Ok(false);
        }
        match self.compiler.output.try_recv() {
            Err(mpsc::TryRecvError::Empty) => Ok(false),
            Err(_) => Err("构建宿主已停止，未发送请求。".into()),
            Ok(r) if r["id"] == 1 => {
                if let Some(reason) = r["error"].as_str().or_else(|| r["ok"]["err"].as_str()) {
                    return Err(reason.to_owned());
                }
                if r["ok"]["ok"] != "out/xide.Studio.xs" {
                    return Err("主控构建结果无效，未加载。".into());
                }
                Ok(true)
            }
            Ok(_) => Ok(false),
        }
    }
}

enum Startup {
    Build(PendingBuild),
    Activate(Host),
}

struct PendingStudio {
    phase: Startup,
    serial: i64,
    origin: StudioOrigin,
    input: String,
    files: Vec<String>,
}

struct Session {
    starting: Option<PendingStudio>,
    probe: Option<probe::Probe>,
    bin: PathBuf,
    installation: Installation,
    root: PathBuf,
    group: String,
    vault: Option<(String, String, String)>,
    settings: Settings,
    catalog: Vec<Vendor>,
    listeners: Vec<Value>,
    suggestions: Value,
    mic: Option<(i64, voice::Control)>,
    dictation: Option<(i64, Host)>,
    config: Profiles,
    document: document::Document,
    history: permissions::History,
    profiles: Host,
    revision: i64,
    resident_review: Option<(ResidentOffer, PathBuf)>,
    studio: Option<Host>,
    app: Option<Host>,
    busy: Option<bool>,
    // Shared by all Studio incarnations behind this editor, including after Esc.
    window_menu: Option<Value>,
    commands: Option<DesktopCommands>,
    page_generation: u64,
    detach: Option<Value>,
    page_ticket: Option<(u64, Value)>,
    draft_serial: u64,
    draft_pending: Option<String>,
    poll: Option<Instant>,
    changing: Option<String>,
    last: String,
    device: crate::io::Device,
    waiting: bool,
    player: crate::io::Device,
    parallel: crate::io::Device,
    channel: String,
    processes: crate::io::Processes,
    // Drop after all child hosts and their handles.
    _bundle: Option<tempfile::TempDir>,
}

impl Session {
    fn new() -> Result<Self> {
        let root = home();
        for sub in [
            "app",
            "scratch/build",
            "session",
            "state",
            "desk/skills",
            "buildbox/build",
        ] {
            fs::create_dir_all(root.join(sub)).map_err(why)?;
        }
        let exe = env::current_exe().map_err(why)?;
        let bundle = if crate::package::embedded(&exe) {
            Some(crate::package::unpack(&exe, &root, "xstudio.exe").map_err(why)?)
        } else {
            None
        };
        let bin = bundle
            .as_ref()
            .map(|d| d.path())
            .unwrap_or_else(|| exe.parent().unwrap())
            .to_owned();
        let group = env::var("X_STUDIO_KEY_GROUP").unwrap_or_else(|_| "x-studio".into());
        let mut settings = Host::start(&bin, &["xide.Settings.xs".into()])?;
        let installation = Installation::resolve(&mut settings, &bin)?;
        let catalog: Vec<Vendor> =
            serde_json::from_value(settings.settings("providers", json!({}))?).map_err(why)?;
        let suggestions = settings.settings("suggestions", json!({}))?;
        let history = permissions::History::load(&mut settings)?;
        let listeners =
            serde_json::from_value(settings.settings("listeners", json!({}))?).map_err(why)?;
        let file = base().join("settings.json");
        let mut profiles = Host::start(
            &bin,
            &[
                "--allow-read".into(),
                format!("controller.Configuration.home={}", path_text(&base())?),
                installation.configuration.clone(),
            ],
        )?;
        if crate::package::checking_boot() {
            profiles.send(json!({"op":"tools","id":profiles.query_id}))?;
            let actual = profiles.response()?;
            if !actual["strands"][0]["tools"]
                .as_array()
                .is_some_and(|tools| tools.iter().any(|tool| tool["name"] == "prepare_desktop"))
            {
                return Err("设置读取组件缺少 prepare_desktop，请检查完整的桌面包。".into());
            }
        }
        let (document, snapshot) =
            document::Document::load(file, || profiles.profile("snapshot", json!({})))?;
        let revision = snapshot["revision"].as_i64().ok_or("缺少设置版本")?;
        let config = if document.damaged {
            empty_profiles()?
        } else {
            serde_json::from_value(snapshot["current"].clone()).map_err(why)?
        };
        let last = fs::read_to_string(root.join("active.txt")).unwrap_or_default();
        Ok(Self {
            bin,
            installation,
            root,
            group,
            vault: None,
            settings: Settings(std::sync::Arc::new(std::sync::Mutex::new(settings))),
            catalog,
            listeners,
            suggestions,
            mic: None,
            dictation: None,
            config,
            document,
            history,
            profiles,
            revision,
            resident_review: None,
            studio: None,
            starting: None,
            probe: None,
            app: None,
            busy: None,
            window_menu: None,
            commands: None,
            page_generation: 0,
            detach: None,
            page_ticket: None,
            draft_serial: 0,
            draft_pending: None,
            poll: None,
            changing: None,
            last,
            device: Default::default(),
            waiting: false,
            player: Default::default(),
            parallel: Default::default(),
            channel: String::new(),
            processes: Default::default(),
            _bundle: bundle,
        })
    }

    fn info(&self) {
        self.info_after(None);
    }

    fn info_after(&self, receipt: Option<&document::Receipt>) {
        let mut data = json!(&self.config);
        data["event"] = json!("settings");
        if let Some(receipt) = receipt {
            data["savedBackup"] = json!(receipt.backup);
            data["syncWarning"] = json!(receipt.warning);
        }
        data["commands"] = json!(self.commands);
        data["revision"] = json!(self.revision);
        data["permissionHistory"] = json!(self.history_available());
        data["permissionCategories"] = self.history.categories();
        data["damaged"] = json!(self.document.damaged);
        data["services"] = json!(self.catalog);
        data["listeners"] = json!(self.listeners);
        data["suggestions"] = self.suggestions.clone();
        data["last"] = json!(!self.last.is_empty());
        let keys = Keys::open(&self.group)
            .and_then(|k| k.list())
            .unwrap_or_default();
        data["keys"] = json!(keys
            .iter()
            .filter(|k| self.vendor(&k.name).is_ok())
            .map(|k| &k.name)
            .collect::<Vec<_>>());
        post(data);
    }

    fn vendor(&self, id: &str) -> Result<Vendor> {
        self.catalog
            .iter()
            .chain(&self.config.custom)
            .find(|v| v.id == id)
            .cloned()
            .ok_or_else(|| "未知的厂商。".into())
    }
    fn request_vendor(&self, request: &Value, supplied: bool) -> Result<Vendor> {
        let id = request["provider"].as_str().ok_or("缺少厂商")?;
        if id == "new" {
            let mut taken: Vec<_> = self.config.custom.iter().map(|v| v.id.clone()).collect();
            taken.extend(
                Keys::open(&self.group)?
                    .list()?
                    .into_iter()
                    .map(|entry| entry.name)
                    .filter(|name| name.to_ascii_lowercase().starts_with("custom-")),
            );
            let url = request["url"].as_str().unwrap_or("").trim();
            let (to, local) = Vendor::target(url, supplied)?;
            let anthropic = request["anthropic"] == true;
            let v: Vendor = checked_reply(self.settings.call(
                "custom_service",
                json!({
                    "taken":taken, "name":request["name"].as_str().unwrap_or(""),
                    "url":url, "anthropic":anthropic, "local":local, "supplied":supplied
                }),
            )?)?;
            if !v.id.starts_with("custom-")
                || taken.iter().any(|id| id.eq_ignore_ascii_case(&v.id))
                || v.anthropic != anthropic
                || v.keyed != (!local || supplied)
                || v.address()?.0 != x_keys::check(&v.id, &to)?
            {
                return Err("新厂商与所选目标不符。".into());
            }
            return Ok(v);
        }
        self.vendor(id)
    }
    // Hold the cooperative settings lock through local dispatch, never through
    // a model response. Saving only a key can leave settings.json byte-identical.
    fn active_model(&mut self, voice: bool) -> Result<(fs::File, BoundService)> {
        let (guard, unchanged) = self.document.lock()?;
        if !unchanged {
            return Err("模型设置已更改，请重新打开 IDE。".into());
        }
        let route = if self.document.damaged {
            Value::Null
        } else {
            self.profiles
                .profile("route", json!({"expected":self.revision,"voice":voice}))?
        };
        if !route.is_null() && route["voice"] != voice {
            return Err("配置与模型用途不符。".into());
        }
        let answer = self.settings.call("bind_model", json!({"route":route}))?;
        if let Some(reason) = answer["err"].as_str() {
            return Err(reason.to_owned());
        }
        let bound: BoundService = serde_json::from_value(answer["ok"].clone()).map_err(why)?;
        let v = &bound.service;
        if (route.is_null() && (!v.id.is_empty() || v.keyed || !v.url.is_empty()))
            || (!route.is_null()
                && (route["chosen"]["provider"] != v.id || self.vendor(&v.id)? != *v))
            || bound.link["id"] != v.id
            || bound.link["url"] != v.url
            || bound.link["keyed"] != v.keyed
            || bound.link["anthropic"] != v.anthropic
            || !self.document.unchanged()?
        {
            return Err("模型设置已经变化，请重新打开 IDE。".into());
        }
        Ok((guard, bound))
    }

    fn stored_voice(&self, bound: BoundService) -> Result<Option<Service>> {
        let BoundService {
            service: vendor,
            policy,
            ..
        } = bound;
        if vendor.id.is_empty() {
            return Ok(None);
        }
        let key = vendor.secret(&self.group)?;
        Ok(Some(Service {
            settings: self.settings.clone(),
            vendor,
            model: policy.model,
            key,
            chat_audio: policy.chat_audio,
            seconds: policy.seconds,
            effort: policy.effort,
        }))
    }

    // Only while holding settings.lock. The session revision resets on each open.
    fn profile_identity(&mut self) -> Result<String> {
        let stamp = self
            .profiles
            .profile("stamp", json!({"expected":self.revision}))?;
        Ok(json!([
            "profile-v2",
            self.group,
            self.document.generation,
            stamp.as_str().ok_or("设置摘要缺失")?
        ])
        .to_string())
    }
    fn prepare(&mut self, change: Value) -> Result<(document::Writer, PublicationPlan)> {
        // Verify the isolated writer first. Missing components must not
        // invalidate the current settings or touch a credential.
        let guard = self.document.writer(&self.bin)?;
        let data = self.profiles.profile(
            "prepare_desktop",
            json!({"expected":self.revision,"change":change}),
        )?;
        let plan = serde_json::from_value(data).map_err(why)?;
        self.document.invalidate()?;
        // Stop the old recording before replacing a credential or publishing a new route.
        self.mic.take();
        if let Some((id, _host)) = self.dictation.take() {
            post(json!({"event":"dictation","token":id,"error":"设置已更改，本轮听写已停止。"}));
        }
        Ok((guard, plan))
    }

    fn publish(
        &mut self,
        writer: &document::Writer,
        plan: PublicationPlan,
    ) -> Result<document::Receipt> {
        let next = serde_json::from_str(&plan.proposed.content).map_err(why)?;
        let saved = self.document.publish(writer, &plan)?;
        let revision = self
            .profiles
            .profile("published", json!({"expected":self.revision}))?
            .as_i64()
            .ok_or("设置已写入但未能确认，请重新打开 IDE。")?;
        self.revision = revision;
        if plan.proposed.restart {
            self.reset_studio();
        }
        self.config = next;
        Ok(saved)
    }

    fn rebuild(&mut self) -> Result<()> {
        let (writer, plan) = self.prepare(json!("rebuild"))?;
        let saved = self.publish(&writer, plan)?;
        post(json!({"event":"rebuilt","path":saved.backup}));
        self.info_after(Some(&saved));
        Ok(())
    }

    fn reset_studio(&mut self) {
        self.studio = None;
        self.history.clear_offer();
        self.resident_review = None;
        self.poll = None;
        self.player = Default::default();
        self.parallel = Default::default();
        self.processes = Default::default();
    }

    fn configure(&mut self, mut request: Value) -> Result<()> {
        let voice = request["voice"] == true;
        let creating = request["provider"] == "new";
        // Never forward the original settings form. The X policy receives no
        // credential value, even for a new vendor or an unsaved probe.
        let fresh = match request["secret"].take() {
            Value::String(s) => {
                let raw = Secret::new(s);
                let trimmed = raw.expose().trim();
                if trimmed.is_empty() {
                    None
                } else if trimmed.len() == raw.expose().len() {
                    Some(raw)
                } else {
                    Some(Secret::new(trimmed.into()))
                }
            }
            _ => None,
        };
        let vendor = if request["provider"] == "" {
            None
        } else {
            Some(self.request_vendor(&request, fresh.is_some())?)
        };
        let op = request["op"].as_str().ok_or("缺少设置操作。")?;
        let list = request["list"] == true;
        let draft = json!({
            "operation":op, "service":vendor, "creating":creating, "voice":voice,
            "model":request["model"].as_str().unwrap_or(""),
            "pause":if voice {request["pause"].as_i64().unwrap_or(-1)} else {self.config.pause as i64},
            "effort":request["effort"].as_str().unwrap_or(""), "listing":list,
            "replaces_key":fresh.is_some(), "current_chat":self.config.chat.selected
        });
        let action: ModelAction = checked_reply(
            self.settings
                .call("desktop_model", json!({"request":draft}))?,
        )?;
        let (change, key) = match action {
            ModelAction::Probe {
                policy,
                listing,
                voice: speech,
            } if op == "probe" && listing == list && speech == voice => {
                let v = vendor.ok_or("请先选择厂商。")?;
                let (_, key) = v.credential(&self.group, creating, fresh)?;
                let service = Service {
                    settings: self.settings.clone(),
                    vendor: v,
                    model: policy.model,
                    key,
                    seconds: policy.seconds,
                    chat_audio: policy.chat_audio,
                    effort: policy.effort,
                };
                return self.start_probe(&request, service, listing, speech);
            }
            ModelAction::Publish { change, key } if op != "probe" => (change, key),
            _ => return Err("模型操作与请求不符。".into()),
        };
        // Only the original form authorizes key access. Validate the whole
        // operation before Configuration enters its pending publication state.
        let mut erase = None;
        let mut store = None;
        match (key, vendor.as_ref()) {
            (KeyAction::VerifyBinding, Some(v)) if op == "save" && fresh.is_none() => {
                v.credential(&self.group, creating, None)?;
            }
            (KeyAction::Replace { restart }, Some(v)) if op == "save" && v.keyed => {
                let key = fresh.ok_or("缺少凭据。")?;
                Vendor::validate_input(&key)?;
                store = Some((&v.id, v.address()?.0, key, restart));
            }
            (KeyAction::Erase, Some(v)) if op == "forget" && !creating && v.keyed => {
                erase = Some(&v.id);
            }
            (KeyAction::Untouched, None) if op == "save" => {}
            (KeyAction::Untouched, Some(v))
                if op == "removeModel" || (op == "forget" && !v.keyed) => {}
            _ => return Err("凭据操作与请求不符。".into()),
        }
        let (writer, plan) = self.prepare(change)?;
        if let Some((id, to, key, restart)) = store {
            Keys::open(&self.group)?.set(id, &to, &key)?;
            if restart {
                self.reset_studio();
            }
        }
        let receipt = self.publish(&writer, plan)?;
        if let Some(id) = erase {
            Keys::open(&self.group)?.remove(id)?;
        }
        self.info_after(Some(&receipt));
        Ok(())
    }

    fn submit(
        &mut self,
        input: &str,
        app: bool,
        files: Vec<String>,
        dialogue: Option<&Value>,
    ) -> Result<()> {
        if dialogue.is_some() && (app || !input.is_empty()) {
            return Err("请在当前问题中单独回复。".into());
        }
        if app {
            self.app.as_mut().ok_or("请先运行应用")?.call(
                1,
                "work.App",
                "reply",
                json!({"input":input}),
                30000,
            )?;
            self.busy = Some(true);
            return Ok(());
        }
        let text = input.trim();
        let action = text.split_whitespace().next().unwrap_or("");
        let header = action
            .starts_with('/')
            .then_some(action)
            .filter(|s| s.len() <= 64)
            .unwrap_or("");
        let attached = !files.is_empty();
        let keep = dialogue.is_none()
            && !attached
            && self.commands.as_ref().is_some_and(|c| text == c.clock);
        let pending = if keep {
            None
        } else {
            self.resident_review.take()
        };
        let hints = json!({
            "head":header, "bare":text==action, "all_items":&text[action.len()..]==" 全部",
            "attached":attached
        });
        let mut args = hints.clone();
        args["started"] = json!(self.studio.is_some());
        args["dialogue"] = json!(dialogue.is_some());
        args["reviewing"] = json!(pending.is_some());
        let target: DesktopInput = checked_reply(self.settings.call("desktop_input", args)?)?;
        match target {
            DesktopInput::Timers => {
                if self.studio.is_some() || dialogue.is_some() || attached {
                    return Err("无法读取独立快照。".into());
                }
                let mut reader = Host::start(
                    &self.bin,
                    &[
                        "--allow-read".into(),
                        format!(
                            "xide.TimerView.desk={}",
                            path_text(&self.root.join("desk"))?
                        ),
                        self.installation.timer.clone(),
                    ],
                )?;
                let message: String =
                    checked_reply(reader.query("xide.TimerView", "inspect", json!({}))?)?;
                post(json!({"event":"answer","text":message,"review":false}));
            }
            DesktopInput::Launch => {
                if self.studio.is_some() || dialogue.is_some() {
                    return Err("主控状态已变化，未发送请求。".into());
                }
                let (_guard, bound) = self.active_model(false)?;
                self.launch_studio(&bound, input, files, hints)?;
            }
            target => {
                let (_guard, bound) = self.active_model(false)?;
                self.deliver(target, bound, input, files, dialogue, pending)?;
            }
        }
        Ok(())
    }

    // Both a live turn and the one-shot startup handoff keep settings.lock
    // from binding the model through dispatch to the verified destination.
    fn deliver(
        &mut self,
        target: DesktopInput,
        bound: BoundService,
        input: &str,
        files: Vec<String>,
        dialogue: Option<&Value>,
        pending: Option<(ResidentOffer, PathBuf)>,
    ) -> Result<()> {
        match target {
            DesktopInput::Launch | DesktopInput::Timers => return Err("主控交付状态无效。".into()),
            DesktopInput::Turn { route, exits } => {
                let finished = if exits {
                    self.processes.finished()
                } else {
                    Vec::new()
                };
                let studio = self.studio.as_mut().ok_or("主控未启动。")?;
                studio.call(
                    1,
                    "xide.Studio",
                    "desktop_turn",
                    json!({
                        "route":route,"input":input,"files":files,"reply":dialogue,
                        "finished":finished,"model":bound.policy.model,"link":bound.link
                    }),
                    600000,
                )?;
                self.poll = Some(Instant::now());
                self.busy = Some(false);
            }
            DesktopInput::Supervise { route } => {
                if self._bundle.is_some()
                    || self.bin.join("release.json").exists()
                    || !files.is_empty()
                    || dialogue.is_some()
                {
                    return Err("仅开发版支持常驻，请勿附加文件。".into());
                }
                let text = input.trim();
                let action = text.split_whitespace().next().unwrap_or("");
                let approval =
                    pending.filter(|_| self.commands.as_ref().is_some_and(|c| text == c.resident));
                self.supervise(bound, route, action, text[action.len()..].trim(), approval)?;
            }
        }
        Ok(())
    }

    fn studio_origin(&self, bound: &BoundService) -> Result<StudioOrigin> {
        let v = &bound.service;
        Ok(StudioOrigin {
            revision: self.revision,
            generation: self.document.generation.clone(),
            model: bound.policy.model.clone(),
            provider: v.id.clone(),
            authority: if v.id.is_empty() {
                String::new()
            } else {
                v.address()?.0
            },
            keyed: v.keyed,
        })
    }

    // Bind only native paths and the host-verified origin. Neither settings
    // nor a build result can supply an executable, grants or a load path.
    fn studio_host(&self, origin: &StudioOrigin, image: String) -> Result<Host> {
        let id = &origin.provider;
        let mut options = vec![
            "--state".into(),
            path_text(&self.root.join("session"))?.to_string(),
            "--allow-project".into(),
            format!("xide.Studio.app={}", path_text(&self.root.join("app"))?),
            "--allow-project".into(),
            format!(
                "xide.Studio.scratch={}",
                path_text(&self.root.join("scratch"))?
            ),
            "--allow-project".into(),
            format!(
                "xide.Studio.buildbox={}",
                path_text(&self.root.join("buildbox"))?
            ),
            "--allow-read".into(),
            format!("xide.Studio.kit={}", path_text(&self.bin)?),
            "--allow-read".into(),
            format!(
                "xide.Studio.compiled={}",
                path_text(&self.root.join("buildbox/build"))?
            ),
            "--allow-program".into(),
            format!("xide.Studio.compiler={}", self.installation.compiler),
            "--allow-write".into(),
            format!("xide.Studio.desk={}", path_text(&self.root.join("desk"))?),
            "--allow-read".into(),
            format!(
                "xide.Studio.images={}",
                path_text(&self.root.join("scratch/build"))?
            ),
            "--allow-read".into(),
            format!("xide.Studio.guide={}", self.installation.guide),
        ];
        if !id.is_empty() {
            options.extend(["--allow-net".into(), origin.authority.clone()]);
            if origin.keyed {
                options.extend([
                    "--allow-key".into(),
                    format!("xide.Studio={id}"),
                    "--key-group".into(),
                    self.group.clone(),
                ]);
            }
        }
        options.push(image);
        Host::launch(&self.bin, &options)
    }

    fn start_phase(&self, opening: StudioOpening, origin: &StudioOrigin) -> Result<Startup> {
        match opening {
            StudioOpening::Installed { .. } => Ok(Startup::Activate(
                self.studio_host(origin, self.installation.studio.clone())?,
            )),
            StudioOpening::Assemble {
                timeout_ms,
                message,
                ..
            } => {
                if !(1..=120000).contains(&timeout_ms) {
                    return Err("编译主控时限无效。".into());
                }
                let deadline = Instant::now() + Duration::from_millis(timeout_ms.into());
                let dir = tempfile::Builder::new()
                    .prefix("studio-")
                    .tempdir_in(&self.root)
                    .map_err(why)?;
                let base = dir.path().canonicalize().map_err(why)?;
                let image = path_text(&base.join("out/xide.Studio.xs"))?.to_owned();
                let compiler = Host::launch(&self.bin, &self.installation.build_args(&base)?)?;
                post(json!({"event":"phase","text":message}));
                Ok(Startup::Build(PendingBuild {
                    compiler,
                    request: Some(json!({
                        "provider":origin.provider, "authority":origin.authority, "keyed":origin.keyed
                    })),
                    dir,
                    image,
                    deadline,
                }))
            }
        }
    }

    fn launch_studio(
        &mut self,
        bound: &BoundService,
        input: &str,
        files: Vec<String>,
        mut hints: Value,
    ) -> Result<()> {
        let origin = self.studio_origin(bound)?;
        hints["origin"] = json!(origin);
        let opening: StudioOpening = checked_reply(self.settings.call("begin_studio", hints)?)?;
        let serial = match opening {
            StudioOpening::Installed { serial } | StudioOpening::Assemble { serial, .. } => serial,
        };
        let phase = self
            .start_phase(opening, &origin)
            .inspect_err(|_| self.cancel_opening(serial))?;
        self.starting = Some(PendingStudio {
            phase,
            serial,
            origin,
            input: input.to_owned(),
            files,
        });
        self.busy = Some(false);
        Ok(())
    }

    fn supervise(
        &mut self,
        bound: BoundService,
        route: Value,
        action: &str,
        id: &str,
        approval: Option<(ResidentOffer, PathBuf)>,
    ) -> Result<()> {
        let mut args = json!({"link":bound.link,"model":bound.policy.model,"profile":self.profile_identity()?});
        // Never pass a plan supplied by the page, even if it knows the command word.
        let mut request = args.clone();
        request["route"] = route;
        request["expected"] = json!(approval.as_ref().map_or("", |(o, _)| o.plan.as_str()));
        let studio = self.studio.as_mut().ok_or("主控未启动。")?;
        let effect: SupervisorRequest =
            checked_reply(studio.query("xide.Studio", "desktop_resident", request)?)?;
        let (message, review) = match effect {
            SupervisorRequest::Inspect { offer } => {
                let work = crate::resident::check(&offer.operation).map_err(why)?;
                args["plan"] = json!(offer.plan);
                args["directory"] = json!(path_text(&work)?);
                let prompt: String =
                    checked_reply(studio.query("xide.Studio", "resident_prompt", args)?)?;
                self.resident_review = Some((offer, work));
                (prompt, true)
            }
            SupervisorRequest::Start { offer } => {
                let (approved, work) = approval.ok_or("请重新确认常驻命令。")?;
                if offer != approved {
                    return Err("命令或归属已变化，请重新核对。".into());
                }
                let id = crate::resident::start(&approved.owner, &approved.operation, &work)
                    .map_err(why)?;
                (
                    format!("已交给独立监督者 {id}。输入 /常驻任务 查看状态，关闭窗口不会停止它。"),
                    false,
                )
            }
            SupervisorRequest::Enumerate { owner } => {
                args["items"] = Value::Array(crate::resident::list(&owner).map_err(why)?);
                let page: Value =
                    checked_reply(studio.query("xide.Studio", "resident_overview", args)?)?;
                let text = page["report"].as_str().ok_or("常驻任务清单无效")?;
                let rows = page["rows"].as_array().ok_or("常驻任务清单无效")?;
                post(json!({"event":"answer","text":text,"residentRows":rows}));
                return Ok(());
            }
            SupervisorRequest::Sample { owner } => {
                let mut request = args.clone();
                request["command"] = json!(action);
                request["item"] = crate::resident::current(id, &owner).map_err(why)?;
                let method: String =
                    checked_reply(studio.query("xide.Studio", "resident_action", request)?)?;
                let (message, notice) = crate::resident::handle(id, &owner, &method, |notice| {
                    args["notice"] = notice.clone();
                    let accepted: bool = checked_reply(studio.query(
                        "xide.Studio",
                        "receive_notice",
                        args.clone(),
                    )?)?;
                    if !accepted {
                        return Err("未接收".into());
                    }
                    Ok(())
                })
                .map_err(why)?;
                if notice.is_some() {
                    studio.call(1, "xide.Studio", "resume_notice", args, 600000)?;
                    self.poll = Some(Instant::now());
                    self.busy = Some(false);
                } else {
                    post(json!({"event":"answer","text":message,"review":false,"resident":false}));
                }
                return Ok(());
            }
        };
        post(json!({"event":"answer","text":message,"review":review,"resident":review}));
        Ok(())
    }

    fn open(&mut self, image: &str) -> Result<()> {
        let number = image.strip_suffix("/work.App.xs").ok_or("镜像路径不正确")?;
        if number.is_empty() || !number.bytes().all(|c| c.is_ascii_digit()) {
            return Err("镜像版本不正确".into());
        }
        let file = self.root.join("scratch/build").join(image);
        if let Some(app) = &mut self.app {
            post(json!({"event":"phase","text":"正在换上新版本"}));
            app.send(json!({"op":"replace","id":3,"images":[file]}))?;
            self.changing = Some(image.into());
            self.busy = Some(true);
            Ok(())
        } else {
            self.app = Some(Host::start(
                &self.bin,
                &[
                    "--state".into(),
                    path_text(&self.root.join("state"))?.to_string(),
                    path_text(&file)?.to_owned(),
                ],
            )?);
            self.activated(image.into(), String::new());
            Ok(())
        }
    }

    fn activated(&mut self, image: String, mut warning: String) {
        self.last = image;
        if let Err(e) = save(&self.root.join("active.txt"), self.last.as_bytes()) {
            if !warning.is_empty() {
                warning.push('\n');
            }
            warning.push_str(&format!(
                "应用已在运行，但未能记录启动版本。下次打开可能仍是旧版。{e}"
            ));
        }
        post(json!({"event":"app","warning":warning}));
    }

    fn replaced(&mut self, reply: Value) -> Result<()> {
        let target = self.changing.take().ok_or("没有待确认的换版。")?;
        let status = self
            .settings
            .call("replacement_status", json!({"packet":reply.to_string()}));
        let reason = reply["error"].as_str().unwrap_or_default();
        match status.as_ref().ok().and_then(Value::as_str) {
            Some("applied") => self.activated(target, String::new()),
            Some("unsaved") => self.activated(target, reason.into()),
            Some("rejected") => return Err(reason.into()),
            _ => {
                self.app = None;
                post(json!({"event":"stopped","app":false}));
                return Err("换版结果未确认，已关闭应用。请核对数据后再打开，勿直接重试。".into());
            }
        }
        Ok(())
    }

    fn cancel_opening(&self, serial: i64) {
        let _ = self
            .settings
            .call("cancel_studio", json!({"serial":serial}));
    }

    fn stop_startup(&mut self) {
        if let Some(pending) = self.starting.take() {
            let serial = pending.serial;
            drop(pending);
            self.cancel_opening(serial);
        }
    }

    fn resume_startup(&mut self, mut pending: PendingStudio) -> Result<()> {
        let ready = match &mut pending.phase {
            Startup::Build(build) => build.poll()?,
            Startup::Activate(host) => host.ready(false)?,
        };
        if !ready {
            self.starting = Some(pending);
            return Ok(());
        }

        let (_guard, bound) = self.active_model(false)?;
        let origin = self.studio_origin(&bound)?;
        if origin != pending.origin {
            return Err("启动期间模型设置已变化，未发送请求。请重新打开 IDE。".into());
        }
        let step: StudioContinuation = checked_reply(self.settings.call(
            "continue_studio", json!({
                "serial":pending.serial, "origin":origin, "built":matches!(pending.phase,Startup::Build(_))
            })
        )?)?;
        match (pending.phase, step) {
            (Startup::Build(build), StudioContinuation::ActivatePrivate { message }) => {
                drop(build.compiler);
                let mut host = self.studio_host(&origin, build.image)?;
                host.private_image = Some(build.dir);
                pending.phase = Startup::Activate(host);
                post(json!({"event":"phase","text":message}));
                self.starting = Some(pending);
                Ok(())
            }
            (Startup::Activate(host), StudioContinuation::DeliverFirst { target }) => {
                self.studio = Some(host);
                self.busy = None;
                self.deliver(target, bound, &pending.input, pending.files, None, None)
            }
            _ => Err("主控启动顺序无效，未发送请求。".into()),
        }
    }

    fn pump(&mut self) -> Result<()> {
        self.poll_recording();
        self.poll_probe();
        if let Some(pending) = self.starting.take() {
            let serial = pending.serial;
            return self
                .resume_startup(pending)
                .inspect_err(|_| self.cancel_opening(serial));
        }
        if self.poll_connector()? || self.poll_native()? {
            return Ok(());
        }
        let Some(app) = self.busy else {
            if let (Some(document), Some(studio)) = (self.detach.take(), self.studio.as_mut()) {
                studio.query("xide.Studio", "detach_page", json!({"document":document}))?;
            }
            return Ok(());
        };
        let host = if app { &mut self.app } else { &mut self.studio };
        let h = host.as_mut().ok_or("宿主未启动")?;
        if self.waiting {
            let value = match self.channel.as_str() {
                "player" => self.player.poll(),
                "parallel" => self.parallel.poll(),
                "process" => self.processes.poll(),
                _ => self.device.poll(),
            };
            if let Some(data) = value {
                self.waiting = false;
                h.call(
                    1,
                    "xide.Studio",
                    "received",
                    json!({"data":data.to_string()}),
                    600000,
                )?;
            }
            return Ok(());
        }
        if !app && self.poll.is_some_and(|t| t <= Instant::now()) {
            self.poll = None;
            h.call(2, "xide.Studio", "status", json!({}), 3000)?;
        }
        let r = match h.output.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(_) => {
                if app {
                    self.app = None;
                    self.changing = None;
                    post(json!({"event":"stopped","app":false}));
                } else {
                    self.reset_studio();
                }
                return Err("宿主已经停止。".into());
            }
            Ok(v) => v,
        };
        if app && self.changing.is_some() {
            if r.get("id").is_none() && r["event"].is_string() {
                return Ok(());
            }
            self.busy = None;
            return self.replaced(r);
        }
        if r["id"] == 2 {
            self.poll = Some(Instant::now() + Duration::from_millis(350));
            if r["ok"].as_str().is_some_and(|s| !s.is_empty()) {
                post(json!({"event":"phase","text":r["ok"]}));
            }
        } else if r["id"] == 1 {
            self.busy = None;
            if let Some(reason) = r["error"].as_str() {
                if !app {
                    self.reset_studio();
                }
                self.changing = None;
                return Err(reason.into());
            }
            if app {
                post(json!({"event":"answer","text":r["ok"]}));
            } else if let Some(data) = r["ok"]["io"].as_str().filter(|s| !s.is_empty()) {
                let op = serde_json::from_str::<Value>(data).map_err(why)?;
                self.channel = op["channel"].as_str().unwrap_or_default().into();
                match self.channel.as_str() {
                    "parallel" => self
                        .parallel
                        .begin(data, &self.group, &self.bin, &self.root),
                    "player" => {
                        if op["start"] == true {
                            post(json!({"event":"unmount"}));
                        }
                        self.player.begin(data, &self.group, &self.bin, &self.root)
                    }
                    "release_job" => {
                        let id = op["id"].as_u64().ok_or("缺少后台命令编号")?;
                        self.processes.release(id)?;
                        post(json!({"event":"answer","text":r["ok"]["message"],"review":false}));
                        return Ok(());
                    }
                    "process" => self.processes.begin(op),
                    _ => self.device.begin(data, &self.group, &self.bin, &self.root),
                }
                self.busy = Some(false);
                self.waiting = true;
                post(json!({"event":"phase","text":"正在等待工具响应"}));
            } else if let Some(screen) = r["ok"]["screen"].as_str().filter(|s| !s.is_empty()) {
                let mut page: Value = serde_json::from_str(screen).map_err(why)?;
                if page["askDraft"] == true {
                    if !Self::draft_matches(&self.page_ticket, &page["request"]) {
                        return Err("草稿与当前页面请求不符。".into());
                    }
                    self.draft_serial = self.draft_serial.checked_add(1).ok_or("审批编号耗尽")?;
                    self.draft_pending = Some(self.draft_serial.to_string());
                    page["decision"] = json!(self.draft_pending);
                }
                if self.channel == "trial" && page["parallel"].as_u64().is_some_and(|n| n > 0) {
                    // Promote the exact pipe that passed the X health checks.
                    self.parallel = std::mem::take(&mut self.device);
                }
                if page["pages"].is_object() {
                    // Only a presentation returned by Studio can create a new document.
                    // Do not expose an attach operation to WebView messages.
                    self.page_generation =
                        self.page_generation.checked_add(1).ok_or("文档编号耗尽")?;
                    let document = h.query(
                        "xide.Studio",
                        "attach_page",
                        json!({"generation":self.page_generation}),
                    )?;
                    let owner = document["id"].as_u64();
                    if document["generation"] != self.page_generation
                        || !matches!(owner, Some(1..=9_007_199_254_740_991))
                        || (owner != Some(1)) != (page["separate"] == true)
                    {
                        return Err("无法绑定应用页面，请重新打开。".into());
                    }
                    self.detach = None;
                    page["document"] = document;
                }
                if let Some(number) = page.get("pageTicket") {
                    let Some((ticket, document)) = &self.page_ticket else {
                        return Ok(());
                    };
                    if number.as_u64() != Some(*ticket) || &page["document"] != document {
                        return Err("页面回执与请求不符。".into());
                    }
                    self.page_ticket = None;
                }
                if let Some(slot) = page["vault"].as_str() {
                    let (group, address) = if let Some(app) = page["app"].as_str() {
                        let host = page["host"].as_str().ok_or("缺少应用服务地址")?;
                        (format!("xapp-{app}"), x_keys::check(slot, host)?)
                    } else {
                        (
                            format!("ext-{}", self.group),
                            crate::io::binding(slot, page["url"].as_str().unwrap_or_default())?,
                        )
                    };
                    self.vault = Some((slot.to_owned(), address, group));
                }
                post(json!({"event":"screen","page":page,"text":r["ok"]["message"]}));
            } else if let Some(path) = r["ok"]["image"].as_str().filter(|s| !s.is_empty()) {
                self.device = Default::default();
                self.open(path)?;
            } else {
                self.device = Default::default();
                if r["ok"]["review"] == true && self.listing_review(&r["ok"]["message"])? {
                    return Ok(());
                }
                post(
                    json!({"event":"answer","text":r["ok"]["message"],"review":r["ok"]["review"]}),
                );
            }
        }
        Ok(())
    }

    // Model-initiated drafts have no page. A page draft stays bound until the
    // final reply, including while the user decides and the worker is idle.
    fn draft_matches(pending: &Option<(u64, Value)>, source: &Value) -> bool {
        match pending {
            Some((number, document)) => {
                source["number"].as_u64() == Some(*number) && &source["document"] == document
            }
            None => source.is_null(),
        }
    }

    fn begin_dictation(&mut self, token: &Value) -> Result<()> {
        let id = token.as_i64().filter(|i| *i > 0).ok_or("录音编号无效")?;
        let (_guard, bound) = self.active_model(true)?;
        let service = self.stored_voice(bound)?;
        let mut host = Host::start(&self.bin, &["controller.Dictate.xs".into()])?;
        let plan: voice::Plan = serde_json::from_value(host.query(
            "controller.Dictate",
            "prepare",
            json!({"id":id,"pause_ms":self.config.pause*1000,
                "service":service.as_ref().map_or("",|s|s.vendor.id.as_str()),
                "seconds":service.as_ref().map_or(0,|s|s.seconds)}),
        )?)
        .map_err(why)?;
        let capture = voice::Control::start(
            &self.bin,
            plan,
            service.as_ref(),
            id,
            self.document.generation.clone(),
        )?;
        self.mic = Some((id, capture));
        self.dictation = Some((id, host));
        Ok(())
    }

    fn poll_recording(&mut self) {
        let Some((id, control)) = self.mic.as_mut() else {
            return;
        };
        let Some(result) = control.poll() else { return };
        let id = *id;
        let generation = control.generation.clone();
        // Audio stays in memory here. Never give the UI, a model, or the X
        // control pipe access to the recording or a general dispatch method.
        let handoff = || -> Result<()> {
            let clip = result?;
            let (_, host) = self
                .dictation
                .as_mut()
                .filter(|(n, _)| *n == id)
                .ok_or("听写已停止。")?;
            let mut answer = host.query(
                "controller.Dictate",
                "captured",
                json!({
                    "id": id, "frames": clip.samples().len(), "peak": clip.peak(), "capped": clip.capped
                }),
            )?;
            if let Some(reason) = answer["err"].as_str() {
                return Err(reason.to_owned());
            }
            let permit = serde_json::from_value(answer["ok"].take()).map_err(why)?;
            // Recheck the generation under the settings lock before making
            // any recording available to a recognizer, even after a key-only edit.
            let (_guard, bound) = self.active_model(true)?;
            if generation != self.document.generation {
                return Err("听写期间设置已更改，本次录音已丢弃。".into());
            }
            let service = self.stored_voice(bound)?;
            let (_, control) = self
                .mic
                .as_mut()
                .filter(|(n, _)| *n == id)
                .ok_or("录音已停止。")?;
            control.recognize(id, &self.bin, clip, permit, service)
        };
        if let Err(error) = handoff() {
            self.mic.take();
            self.dictation = None;
            post(json!({"event":"dictation","token":id,"error":error}));
        }
    }

    fn update_dictation(&mut self, request: &Value) -> Result<()> {
        let Some((id, host)) = self.dictation.as_mut() else {
            return Ok(());
        };
        if request["token"].as_i64() != Some(*id) {
            return Ok(());
        }
        let reply = host.query(
            "controller.Dictate",
            "update",
            json!({
                "id":*id,"ms":request["ms"],"event":request["signal"],
                "input_text":request["input"],"safe":request["safe"]
            }),
        )?;
        // The recognizer and the countdown may outlive a change from a
        // second window. Keep any existing draft but never submit it there.
        if matches!(
            reply["step"].as_str(),
            Some("countdown" | "review" | "send")
        ) {
            let (_guard, unchanged) = self.document.lock()?;
            if !unchanged
                || !self.mic.as_ref().is_some_and(|(n, control)| {
                    n == id && control.generation == self.document.generation
                })
            {
                return Err("听写期间设置已更改，已停止自动发送。".into());
            }
        }
        post(json!({"event":"dictation","token":*id,"reply":reply}));
        if matches!(
            reply["step"].as_str(),
            Some("cancelled" | "send" | "review")
        ) {
            self.mic.take();
            self.dictation = None;
        }
        Ok(())
    }

    fn receive(&mut self, request: Value) -> Result<()> {
        let op = request["op"].as_str().unwrap_or("");
        // Preview and studio requests share the busy slot. Dictation has its own host
        // and must keep receiving control messages while that slot is occupied.
        match op {
            "detachPage" => {
                // A native window may be closed while the IDE is doing unrelated work.
                // Wait for the shared control pipe to be idle before releasing its page.
                let document = &request["document"];
                if document["generation"] == self.page_generation
                    && document["id"].as_u64().is_some_and(|n| n > 1)
                {
                    self.detach = Some(document.clone());
                }
            }
            "page"
                if self.busy.is_some()
                    || self.detach.is_some()
                    || self.page_ticket.is_some()
                    || self.draft_pending.is_some() =>
            {
                let message = &request["message"];
                post(json!({"event":"error","pageTicket":message["number"],
                    "document":message["document"],"text":"应用已切换或有其他操作正在执行。"}));
            }
            "cancelProbe" => {
                if let Some(ticket) = request["ticket"].as_u64() {
                    self.cancel_probe(Some(ticket));
                }
            }
            "permissions" => self.permission_request(&request),
            "record" => {
                if let Err(error) = self.begin_dictation(&request["token"]) {
                    post(json!({"event":"dictation","token":request["token"],"error":error}));
                }
            }
            "dictation" => {
                if let Err(error) = self.update_dictation(&request) {
                    self.mic.take();
                    self.dictation = None;
                    post(json!({"event":"dictation","token":request["token"],"error":error}));
                }
            }
            "cancel" | "finish" => {
                if let Some((id, tx)) = &self.mic {
                    if request["token"].as_i64() == Some(*id) {
                        if op == "cancel" {
                            self.mic.take();
                            self.dictation = None;
                        } else {
                            tx.finish();
                        }
                    }
                }
            }
            _ => return self.receive_task(request),
        }
        Ok(())
    }

    fn receive_task(&mut self, request: Value) -> Result<()> {
        let op = request["op"].as_str().unwrap_or("");
        if matches!(
            op,
            "save" | "removeModel" | "forget" | "rebuildSettings" | "stop" | "probe"
        ) {
            self.cancel_probe(None);
        }
        if op == "probe" {
            let ticket = request["ticket"].clone();
            let outcome = if self.busy.is_some() {
                Err("请等待当前操作结束。".into())
            } else {
                self.configure(request)
            };
            if let Err(e) = outcome {
                post(json!({"event":"probe","ticket":ticket,"result":{"error":e}}));
            }
            return Ok(());
        }
        if matches!(op, "save" | "removeModel" | "forget" | "rebuildSettings")
            && request["revision"].as_i64() != Some(self.revision)
        {
            return Err("设置页面已过期，请重新打开设置。".into());
        }
        if op == "rememberListing" && self.busy.is_none() {
            return self.answer_listing(&request, false);
        }
        // Only an idle, standalone command from the trusted editor can
        // retain an offer. An app reply and an attachment are never consent.
        let input = request["input"].as_str().filter(|_| {
            op == "submit"
                && self.busy.is_none()
                && request["app"] != true
                && request.get("dialogue").is_none()
        });
        let command = self.commands.as_ref().zip(input);
        let standalone = request
            .get("files")
            .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty));
        if self.history.write_pending() && command.is_some_and(|(c, s)| s.trim() == c.confirm) {
            if !standalone {
                self.history.clear_offer();
                return Err("写入确认不能附带文件，请重新申请。".into());
            }
            return self.answer_listing(&request, true);
        }
        if !standalone || !command.is_some_and(|(c, s)| s == c.clock) {
            self.history.clear_offer();
        }
        if op == "stop" {
            self.stop_startup();
            let cancelled = self.stop_native();
            self.draft_pending = None;
            self.resident_review = None;
            self.page_ticket = None;
            self.detach = None;
            self.device = Default::default();
            self.waiting = false;
            if self.busy.take() == Some(true) {
                self.app = None;
                self.changing = None;
            } else {
                self.reset_studio();
            }
            cancelled?;
            post(json!({"event":"stopped","app":self.app.is_some()}));
        } else if self.busy.is_none() {
            match op {
                "init" => {
                    // A second subscription must not restart an installed application.
                    if let Some(items) = &self.window_menu {
                        post(json!({"event":"windowMenu","items":items}));
                        self.info();
                        return Ok(());
                    }
                    let tray = request["tray"] == true;
                    let installed = self.bin.join("release.json").is_file();
                    let resume = env::args().nth(1).as_deref() == Some("--app");
                    let mut reply = self.settings.call(
                        "window_plan",
                        json!({
                            "tray":tray, "installed":installed, "resume":resume,
                        }),
                    )?;
                    let plan: x_window_host::Plan =
                        serde_json::from_value(reply.clone()).map_err(why)?;
                    let commands: DesktopCommands =
                        serde_json::from_value(reply["commands"].take()).map_err(why)?;
                    if !plan.valid(tray) || !reply["menu"].is_object() || !commands.valid() {
                        return Err("窗口方案无效，请检查安装目录。".into());
                    }
                    let release = commands.release.clone();
                    self.commands = Some(commands);
                    self.window_menu = Some(reply["menu"].clone());
                    crate::desktop::install(plan, reply["menu"].take());
                    self.info();
                    match reply["startup"].as_str() {
                        Some("release") if installed => {
                            self.submit(&release, false, vec![], None)?
                        }
                        Some("resume") if resume && !installed => self.open(&self.last.clone())?,
                        Some("idle") => {}
                        _ => return Err("无法识别窗口启动请求。".into()),
                    }
                }
                "vault" => {
                    let (slot, address, group) =
                        self.vault.as_ref().ok_or("请先选择要设置凭据的服务。")?;
                    let keys = Keys::open(group)?;
                    if request["forget"] == true {
                        keys.remove(slot)?;
                    } else {
                        let secret =
                            Secret::new(request["value"].as_str().unwrap_or("").trim().to_owned());
                        keys.set(slot, address, &secret)?;
                    }
                    self.vault = None;
                    post(json!({"event":"answer","text":"已更新系统凭据。"}));
                }
                "chooseDraft" => {
                    let Some(ticket) = self.draft_pending.as_deref() else {
                        return Ok(());
                    };
                    if request["ticket"].as_str() != Some(ticket)
                        || !Self::draft_matches(&self.page_ticket, &request["request"])
                    {
                        return Ok(());
                    }
                    self.draft_pending = None;
                    self.studio.as_mut().ok_or("应用已停止。")?.call(
                        1,
                        "xide.Studio",
                        "choose_draft",
                        json!({"allow":request["allow"] == true}),
                        60000,
                    )?;
                    self.busy = Some(false);
                }
                "observed" => {
                    self.studio.as_mut().ok_or("请重新试运行。")?.call(
                        1,
                        "xide.Studio",
                        "observed",
                        json!({"document":request["document"],"data":request["data"],"photo":request["photo"]}),
                        600000,
                    )?;
                    self.poll = Some(Instant::now());
                    self.busy = Some(false);
                }
                "page" => {
                    let message = &request["message"];
                    let ticket = message["number"].as_u64().ok_or("缺少页面调用编号")?;
                    self.page_ticket = Some((ticket, message["document"].clone()));
                    self.studio.as_mut().ok_or("请重新打开应用。")?.call(
                        1,
                        "xide.Studio",
                        "page_call",
                        json!({"message":message}),
                        60000,
                    )?;
                    self.busy = Some(false);
                }
                "resume" => self.open(&self.last.clone())?,
                "rebuildSettings" => self.rebuild()?,
                "save" | "removeModel" | "forget" => self.configure(request)?,
                "submit" => self.submit(
                    request["input"].as_str().ok_or("没有输入")?,
                    request["app"] == true,
                    match request.get("files") {
                        None => vec![],
                        Some(value) => {
                            serde_json::from_value(value.clone()).map_err(|_| "附件列表无效。")?
                        }
                    },
                    request.get("dialogue"),
                )?,
                _ => {}
            }
        }
        Ok(())
    }
}

pub fn start() -> (Sender<Value>, thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel::<Value>();
    let handle = thread::spawn(move || {
        // Wait for the embedded page to subscribe before reporting startup errors.
        let Ok(first) = rx.recv() else { return };
        if first["op"] == "shutdown" {
            return;
        }
        let mut s = match Session::new() {
            Ok(s) => s,
            Err(e) => {
                post(json!({"event":"error","text":e}));
                return;
            }
        };
        if let Err(e) = s.receive(first) {
            post(json!({"event":"error","text":e}));
        }
        loop {
            let done = match rx.recv_timeout(Duration::from_millis(32)) {
                Ok(request) if request["op"] == "shutdown" => {
                    s.mic.take();
                    s.probe.take();
                    break;
                }
                Ok(request) => s.receive(request),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(_) => Ok(()),
            };
            if let Err(e) = done.and_then(|_| s.pump()) {
                s.stop_startup();
                let _ = s.stop_native();
                s.busy = None;
                s.waiting = false;
                s.device = Default::default();
                let mut report = json!({"event":"error","text":e});
                if let Some((ticket, document)) = s.page_ticket.take() {
                    report["document"] = document;
                    report["pageTicket"] = json!(ticket);
                }
                post(report);
            }
        }
        let _ = s.stop_native();
    });
    (tx, handle)
}
