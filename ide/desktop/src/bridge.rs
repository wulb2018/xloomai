//! Desktop capabilities available only to the built-in document. No command lines,
//! arbitrary paths, URLs, scripts or raw xhost packets cross the web boundary.
use crate::desktop::post;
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

pub fn home() -> PathBuf {
    env::var_os("X_STUDIO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("USERPROFILE").unwrap()).join("xloom-studio"))
}

#[derive(Default, Serialize, Deserialize)]
struct Profiles {
    selected: String,
    profiles: BTreeMap<String, Vec<String>>,
}

struct Host {
    child: Child,
    output: Receiver<Value>,
}

impl Host {
    fn start(bin: &Path, args: &[String]) -> Result<Self> {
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
        let err = thread::spawn(move || {
            BufReader::new(errors)
                .lines()
                .map_while(std::result::Result::ok)
                .last()
                .unwrap_or_default()
        });
        let host = Self { child, output };
        let mut active = false;
        loop {
            let event = match host.output.recv_timeout(Duration::from_secs(14)) {
                Ok(v) => v,
                Err(mpsc::RecvTimeoutError::Timeout) => return Err("宿主启动超时".into()),
                Err(_) => return Err(format!("宿主没有启动。{}", err.join().unwrap_or_default())),
            };
            match event["event"].as_str() {
                Some("active") => active = true,
                Some("fault") => return Err(event["reason"].as_str().unwrap_or("织入失败").into()),
                Some("ready") if active => return Ok(host),
                Some("ready") => return Err("线未激活，请检查依赖和应用数据。".into()),
                _ => {}
            }
        }
    }

    fn send(&mut self, op: Value) -> Result<()> {
        let pipe = self.child.stdin.as_mut().ok_or("宿主已关闭")?;
        writeln!(pipe, "{op}").map_err(why)
    }

    fn call(&mut self, id: i32, strand: &str, tool: &str, args: Value, timeout: u32) -> Result<()> {
        self.send(
            json!({"id":id,"op":"call","strand":strand,"tool":tool,"args":args,"limit_ms":timeout}),
        )
    }

    fn settings(&mut self, tool: &str, args: Value) -> Result<Value> {
        self.call(1, "xide.Settings", tool, args, 5000)?;
        loop {
            let mut r = self
                .output
                .recv_timeout(Duration::from_secs(6))
                .map_err(why)?;
            if r["id"] == 1 {
                if let Some(e) = r["error"].as_str() {
                    return Err(e.into());
                }
                return Ok(r["ok"].take());
            }
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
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

struct Session {
    bin: PathBuf,
    root: PathBuf,
    group: String,
    settings: Host,
    catalog: Value,
    config: Profiles,
    studio: Option<Host>,
    app: Option<Host>,
    busy: Option<bool>,
    poll: Option<Instant>,
    changing: Option<String>,
    last: String,
}

impl Session {
    fn new() -> Result<Self> {
        let root = home();
        for sub in ["app", "scratch/build", "session", "state"] {
            fs::create_dir_all(root.join(sub)).map_err(why)?;
        }
        let bin = env::current_exe()
            .map_err(why)?
            .parent()
            .unwrap()
            .to_owned();
        let group = env::var("X_STUDIO_KEY_GROUP").unwrap_or_else(|_| "x-studio".into());
        let mut settings = Host::start(&bin, &["xide.Settings.xs".into()])?;
        let catalog = settings.settings("providers", json!({}))?;
        let file = root.join("settings.json");
        let config = if file.exists() {
            let text = fs::read_to_string(file).map_err(why)?;
            serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(why)?
        } else {
            Profiles::default()
        };
        let last = fs::read_to_string(root.join("active.txt")).unwrap_or_default();
        Ok(Self {
            bin,
            root,
            group,
            settings,
            catalog,
            config,
            studio: None,
            app: None,
            busy: None,
            poll: None,
            changing: None,
            last,
        })
    }

    fn info(&self) {
        post(
            json!({"event":"settings","profiles":self.config.profiles,"selected":self.config.selected,
            "services":self.catalog,"last":!self.last.is_empty()}),
        );
    }

    // The UI can select an id, never an address.
    fn endpoint(&self, id: &str) -> Result<String> {
        let url = self
            .catalog
            .as_array()
            .and_then(|a| a.iter().find(|x| x["id"] == id))
            .and_then(|x| x["url"].as_str())
            .ok_or("未知的厂商")?;
        if id == "ollama" {
            return Ok("127.0.0.1:11434".into());
        }
        let name = url
            .strip_prefix("https://")
            .and_then(|s| s.split('/').next())
            .ok_or("厂商地址不正确")?;
        Ok(format!("{name}:443"))
    }

    fn choose(&mut self, mut request: Value) -> Result<()> {
        let provider = request["provider"].as_str().ok_or("缺少厂商")?;
        let answer = self.settings.settings(
            "choose",
            json!({"current":self.config,"provider":provider,"model":request["model"]}),
        )?;
        if let Some(e) = answer["err"].as_str() {
            return Err(e.into());
        }
        let next: Profiles = serde_json::from_value(answer["ok"].clone()).map_err(why)?;
        if !next.selected.is_empty() && next.selected != "ollama" {
            let to = self.endpoint(&next.selected)?;
            let keys = Keys::open(&self.group)?;
            if let Value::String(s) = request["secret"].take() {
                if !s.is_empty() {
                    keys.set(&next.selected, &to, &Secret::new(s))?;
                }
            }
            if !keys
                .list()?
                .iter()
                .any(|entry| entry.name == next.selected && entry.to == to)
            {
                return Err("请填写这家厂商的 API key。".into());
            }
        }
        save(
            &self.root.join("settings.json"),
            &serde_json::to_vec_pretty(&next).map_err(why)?,
        )?;
        self.config = next;
        self.studio = None;
        self.info();
        Ok(())
    }

    fn submit(&mut self, input: &str, app: bool) -> Result<()> {
        if app {
            self.app.as_mut().ok_or("请先运行应用")?.call(
                1,
                "work.App",
                "reply",
                json!({"input":input}),
                30000,
            )?;
        } else {
            let id = &self.config.selected;
            if self.studio.is_none() {
                let mut options = vec![
                    "--state".into(),
                    self.root.join("session").display().to_string(),
                    "--allow-project".into(),
                    format!("xide.Studio.app={}", self.root.join("app").display()),
                    "--allow-project".into(),
                    format!(
                        "xide.Studio.scratch={}",
                        self.root.join("scratch").display()
                    ),
                    "--allow-read".into(),
                    format!(
                        "xide.Studio.images={}",
                        self.root.join("scratch/build").display()
                    ),
                    "--allow-read".into(),
                    format!("xide.Studio.guide={}", self.bin.join("guide").display()),
                ];
                if !id.is_empty() {
                    options.extend(["--allow-net".into(), self.endpoint(id)?]);
                    if id != "ollama" {
                        options.extend([
                            "--allow-key".into(),
                            format!("xide.Studio={id}"),
                            "--key-group".into(),
                            self.group.clone(),
                        ]);
                    }
                }
                options.push("xide.Studio.xs".into());
                self.studio = Some(Host::start(&self.bin, &options)?);
            }
            let model = self
                .config
                .profiles
                .get(id)
                .and_then(|a| a.first())
                .map_or("", String::as_str);
            self.studio.as_mut().unwrap().call(
                1,
                "xide.Studio",
                "submit",
                json!({"input":input,"model":model,"provider":id}),
                600000,
            )?;
            self.poll = Some(Instant::now());
        }
        self.busy = Some(app);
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
                    self.root.join("state").display().to_string(),
                    file.display().to_string(),
                ],
            )?);
            self.activated(image.into())
        }
    }

    fn activated(&mut self, image: String) -> Result<()> {
        self.last = image;
        save(&self.root.join("active.txt"), self.last.as_bytes())?;
        post(json!({"event":"app"}));
        Ok(())
    }

    fn pump(&mut self) -> Result<()> {
        let Some(app) = self.busy else { return Ok(()) };
        let host = if app { &mut self.app } else { &mut self.studio };
        let h = host.as_mut().ok_or("宿主未启动")?;
        if !app && self.poll.is_some_and(|t| t <= Instant::now()) {
            self.poll = None;
            h.call(2, "xide.Studio", "status", json!({}), 3000)?;
        }
        let r = match h.output.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(_) => {
                *host = None;
                return Err("宿主已经停止。".into());
            }
            Ok(v) => v,
        };
        if r["id"] == 2 {
            self.poll = Some(Instant::now() + Duration::from_millis(350));
            if r["ok"].as_str().is_some_and(|s| !s.is_empty()) {
                post(json!({"event":"phase","text":r["ok"]}));
            }
        } else if r["id"] == 1 || r["id"] == 3 {
            self.busy = None;
            if let Some(reason) = r["error"].as_str() {
                if !app {
                    self.studio = None;
                }
                self.changing = None;
                return Err(reason.into());
            }
            if r["id"] == 3 {
                if let Some(target) = self.changing.take() {
                    self.activated(target)?;
                }
            } else if app {
                post(json!({"event":"answer","text":r["ok"]}));
            } else if let Some(path) = r["ok"]["image"].as_str().filter(|s| !s.is_empty()) {
                self.open(path)?;
            } else {
                post(
                    json!({"event":"answer","text":r["ok"]["message"],"review":r["ok"]["review"]}),
                );
            }
        }
        Ok(())
    }

    fn receive(&mut self, request: Value) -> Result<()> {
        let op = request["op"].as_str().unwrap_or("");
        if op == "stop" {
            if self.busy.take() == Some(true) {
                self.app = None;
                self.changing = None;
            } else {
                self.studio = None;
            }
            post(json!({"event":"stopped","app":self.app.is_some()}));
        } else if self.busy.is_none() {
            match op {
                "init" => {
                    self.info();
                    if env::args().nth(1).as_deref() == Some("--app") {
                        self.open(&self.last.clone())?;
                    }
                }
                "resume" => self.open(&self.last.clone())?,
                "save" => self.choose(request)?,
                "submit" => self.submit(
                    request["input"].as_str().ok_or("没有输入")?,
                    request["app"] == true,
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
                Ok(request) if request["op"] == "shutdown" => break,
                Ok(request) => s.receive(request),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(_) => Ok(()),
            };
            if let Err(e) = done.and_then(|_| s.pump()) {
                s.busy = None;
                post(json!({"event":"error","text":e}));
            }
        }
    });
    (tx, handle)
}
