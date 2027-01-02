//! Stable, local launcher for one user-managed foreground application.
//! The publisher, packages, allowed roles and system inventory are provisioned
//! separately from candidate files. Only controller.Updates gets a Launcher.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsString,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use x_agent::{Response, Tools};
use x_runtime::{
    release::{
        self, digest,
        launcher::{Health, Launch, Launcher, Phase, Proposal, Supervisor},
        Bundle, Digest, Kind, Limits, Platform, Policy,
    },
    Runtime,
};

const WAIT: Duration = Duration::from_secs(120);
const LIMIT: usize = 512 << 20;
const NAME: &str = "controller.Updates";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Edition {
    version: String,
    archive: String,
    schema: String,
    permissions: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    installation: String,
    product: String,
    publisher: String,
    executables: Vec<String>,
    provided: BTreeMap<String, String>,
    editions: Vec<Edition>,
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex<const N: usize>(s: &str) -> Result<[u8; N]> {
    ensure!(
        s.len() == N * 2
            && s.bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
        x_ide_text::t!("无效的小写十六进制登记值")
    );
    let mut out = [0; N];
    for (i, v) in out.iter_mut().enumerate() {
        *v = u8::from_str_radix(&s[2 * i..2 * i + 2], 16)?;
    }
    Ok(out)
}
fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let meta = path
        .symlink_metadata()
        .with_context(|| x_ide_text::t!("无法读取 {1}", path.display()))?;
    ensure!(
        meta.is_file() && meta.len() <= limit as u64,
        x_ide_text::t!("文件类型或大小不符")
    );
    let mut b = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut b)?;
    ensure!(b.len() as u64 == meta.len(), x_ide_text::t!("读取时文件大小发生变化"));
    Ok(b)
}
impl Registry {
    fn policy(&self) -> Result<Policy> {
        let mut ids = BTreeSet::new();
        let mut archives = BTreeSet::new();
        for v in &self.editions {
            ensure!(
                ids.insert(&v.version) && archives.insert(unhex::<32>(&v.archive)?),
                x_ide_text::t!("登记版本或成品重复")
            );
        }
        let mut roles = BTreeMap::new();
        for id in &self.executables {
            roles.insert(unhex(id)?, Kind::Executable);
        }
        Ok(Policy {
            publisher: unhex(&self.publisher)?,
            product: self.product.clone(),
            target: Platform::host(),
            bundle: Bundle::Application,
            limits: Limits {
                count: 4096,
                packed: LIMIT,
                expanded: LIMIT,
                single: LIMIT,
            },
            roles,
            provided: self.provided.clone(),
        })
    }
    fn find(&self, version: &str) -> Result<&Edition> {
        self.editions
            .iter()
            .find(|e| e.version == version)
            .context(x_ide_text::t!("版本未在受信目录登记"))
    }
    fn check(&self, p: &Proposal) -> Result<()> {
        let old = self.find(&p.from_version)?;
        let new = self.find(&p.to_version)?;
        ensure!(
            old.schema == new.schema
                && self.product == p.product
                && new.archive == hex(&p.digest)
                && permissions(new)? == p.permissions,
            x_ide_text::t!("更新提案和受信目录不一致")
        );
        Ok(())
    }
}
fn permissions(e: &Edition) -> Result<Digest> {
    digest(&serde_json::to_vec(&e.permissions)?)
}

fn command(path: &Path, work: &Path) -> Command {
    let mut cmd = Command::new(path);
    // Input methods and other platform components can create relative files.
    // Neither a probe nor a normal foreground launch may use a code slot as cwd.
    cmd.current_dir(work).env_clear();
    for k in [
        "SystemDrive",
        "SystemRoot",
        "WINDIR",
        "TEMP",
        "TMP",
        "TMPDIR",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMDATA",
        "HOME",
        "LANG",
        "LC_ALL",
    ] {
        if let Some(v) = env::var_os(k) {
            cmd.env(k, v);
        }
    }
    cmd
}
fn work_dir(store: &Path) -> Result<PathBuf> {
    let work = store.with_file_name("work");
    match std::fs::create_dir(&work) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    let meta = work.symlink_metadata()?;
    ensure!(meta.is_dir(), x_ide_text::t!("应用工作目录无效"));
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        ensure!(
            meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            x_ide_text::t!("工作目录不能重定向")
        );
    }
    Ok(work)
}

// One fresh child and a private channel (the exit status of that exact child).
fn probe(path: &Path) -> Result<()> {
    let work = tempfile::Builder::new().prefix("x-check-").tempdir()?;
    let mut child = command(path, work.path())
        .env(x_bundle::BOOT_CHECK, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context(x_ide_text::t!("无法启动本机健康检查，请核对入口和系统依赖"))?;
    let end = Instant::now() + Duration::from_secs(25);
    while Instant::now() < end {
        match child.try_wait() {
            Ok(Some(status)) => {
                ensure!(
                    status.code() == Some(x_bundle::READY.into()),
                    x_ide_text::t!("应用未就绪，请核对本机依赖与应用入口（{1}）", status)
                );
                return Ok(());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    bail!("{}", x_ide_text::t!("未能在时限内核实应用启动"))
}
struct Grant {
    proposal: Proposal,
    rollback: bool,
    config: Vec<u8>,
}
struct Host {
    registry: Registry,
    grant: OnceLock<Grant>,
    healthy: OnceLock<Proposal>,
    failure: OnceLock<String>,
}
impl Host {
    fn configured(&self, content: &[u8], version: &str) -> Result<String> {
        let [product, installed, archive, origin]: [String; 4] = serde_json::from_slice(content)?;
        ensure!(
            product == self.registry.product
                && installed == version
                && archive == self.registry.find(version)?.archive,
            x_ide_text::t!("安装身份与登记不符")
        );
        Ok(origin)
    }
    fn current(&self, app: &Launcher) -> Result<Launch> {
        let launch = app.current()?;
        let op = self.configured(&read(&launch.config, 65536)?, &launch.version)?;
        // A new offer can supersede a committed operation. In that case its
        // configuration still belongs to the previous, already committed slot.
        if !op.is_empty() {
            match app.read(&op) {
                Ok(s) => ensure!(
                    s.phase == Phase::Committed && s.proposal.to_version == launch.version,
                    x_ide_text::t!("候选启动尚未提交，请核对更新并回退")
                ),
                Err(e) if e.to_string() == "unknown operation" => {}
                Err(e) => return Err(e),
            }
        }
        Ok(launch)
    }
}
impl Supervisor for Host {
    fn approved(&self, p: &Proposal) -> bool {
        self.grant
            .get()
            .is_some_and(|g| g.proposal == *p && !g.rollback)
    }
    fn trusted(&self, p: &Proposal) -> bool {
        self.registry.check(p).is_ok()
    }
    fn rollback_allowed(&self, p: &Proposal) -> bool {
        self.grant.get().is_some_and(|g| g.proposal == *p) && self.trusted(p)
    }
    fn convert(&self, p: &Proposal, snapshot: &[u8]) -> Result<Vec<u8>> {
        ensure!(self.approved(p), x_ide_text::t!("更新未经确认"));
        self.configured(snapshot, &p.from_version)?;
        Ok(self.grant.get().context(x_ide_text::t!("缺少确认"))?.config.clone())
    }
    fn switch(&self, p: &Proposal, l: &Launch, restoring: bool) -> Result<()> {
        let expected = if restoring {
            &p.from_version
        } else {
            &p.to_version
        };
        ensure!(&l.version == expected, x_ide_text::t!("切换版本不符"));
        let origin = self.configured(&read(&l.config, 65536)?, expected)?;
        ensure!(
            restoring || origin == p.operation,
            x_ide_text::t!("启动配置未绑定到本次更新")
        );
        if let Err(e) = probe(&l.path) {
            let _ = self.failure.set(format!("{e:#}"));
            return Err(e);
        }
        if !restoring {
            ensure!(self.healthy.set(p.clone()).is_ok(), x_ide_text::t!("重复启动候选"));
        }
        Ok(())
    }
    fn health(&self, p: &Proposal) -> Result<Health> {
        // Losing this process loses the launch evidence. Never launch it again
        // to manufacture a positive result after an interrupted switch.
        Ok(if self.healthy.get() == Some(p) {
            Health::Passed
        } else {
            Health::Failed
        })
    }
    fn stop(&self, _: &Launch) -> Result<()> {
        bail!("{}", x_ide_text::t!("前台安装器不提供服务管理"))
    }
}

struct Controller {
    rt: Runtime,
    id: x_runtime::StrandId,
}
fn controller_image(dir: &Path, english: bool) -> PathBuf {
    let en = dir.join("en/controller.Updates.xs");
    if english && en.is_file() {
        en
    } else {
        dir.join("controller.Updates.xs")
    }
}

#[test]
fn installer_language() {
    let en_ui = std::env::var("X_TEST_INSTALL_LANGUAGE").as_deref() == Ok("en");
    x_ide_text::set(if en_ui { x_ide_text::Lang::En } else { x_ide_text::Lang::Zh });
    let error = unhex::<1>("Z").unwrap_err().to_string();
    assert_eq!(error, if en_ui {
        "Invalid lowercase hexadecimal registration value"
    } else {
        "无效的小写十六进制登记值"
    });
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let zh = dir.join("controller.Updates.xs");
    let en = dir.join("en/controller.Updates.xs");
    assert_eq!(controller_image(dir, true), zh);
    std::fs::create_dir(dir.join("en")).unwrap();
    std::fs::write(&en, []).unwrap();
    assert_eq!(controller_image(dir, false), zh);
    assert_eq!(controller_image(dir, x_ide_text::english()), if en_ui { en.clone() } else { zh });
    assert_eq!(controller_image(dir, true), en);
}

impl Controller {
    fn new(dir: &Path, app: Arc<Launcher>) -> Result<Self> {
        let rt = Runtime::new().map_err(anyhow::Error::msg)?;
        rt.allow_launcher(NAME, "launcher", app, WAIT)
            .map_err(anyhow::Error::msg)?;
        let id = rt
            .weave(&controller_image(dir, x_ide_text::english()))
            .map_err(anyhow::Error::msg)?;
        ensure!(
            rt.run_until(WAIT, |r| !r.has_pending()) && rt.strand_name(id).as_deref() == Some(NAME),
            x_ide_text::t!("安装控制器未就绪")
        );
        Ok(Self { rt, id })
    }
    fn call(&self, name: &str, args: Value) -> Result<Value> {
        let tools = Tools::bind(&self.rt, self.id).map_err(anyhow::Error::msg)?;
        let Response::Value(mut v) = tools
            .call_within(name, &args.to_string(), None, Some(WAIT))
            .map_err(anyhow::Error::msg)?
        else {
            bail!("{}", x_ide_text::t!("安装器响应类型无效"))
        };
        ensure!(
            v.get("ok").is_some(),
            x_ide_text::t!("X 安装控制器拒绝操作，请重新核对：{1}", v["err"])
        );
        Ok(v["ok"].take())
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        self.rt.unweave(self.id);
    }
}
struct Session {
    control: Controller,
    host: Arc<Host>,
    app: Arc<Launcher>,
    policy: Policy,
    store: PathBuf,
}
impl Session {
    fn open() -> Result<Self> {
        let exe = env::current_exe()?;
        let dir = exe.parent().context(x_ide_text::t!("缺少稳定目录"))?;
        let store = dir.join("store");
        let registry: Registry =
            serde_json::from_slice(&read(&dir.join("product.json"), 1 << 20)?)?;
        let policy = registry.policy()?;
        let host = Arc::new(Host {
            registry,
            grant: OnceLock::new(),
            healthy: OnceLock::new(),
            failure: OnceLock::new(),
        });
        let app = Arc::new(Launcher::open(
            store.clone(),
            policy.clone(),
            host.clone(),
            WAIT,
        )?);
        let control = Controller::new(dir, app.clone())?;
        Ok(Self {
            control,
            host,
            app,
            policy,
            store,
        })
    }
    fn candidate<'a>(&self, bytes: &'a [u8]) -> Result<release::Verified<'a>> {
        let verified = release::verify(bytes, &self.policy)?;
        let edition = self.host.registry.find(&verified.manifest().version)?;
        ensure!(
            edition.archive == hex(&verified.archive_digest()),
            x_ide_text::t!("签名包与独立登记不符")
        );
        Ok(verified)
    }
    fn consent(
        &self,
        action: &str,
        candidate: &Edition,
        state: Option<&release::launcher::State>,
        answer: Option<&str>,
    ) -> Result<Option<Vec<u8>>> {
        let catalog = &self.host.registry;
        let mut review = json!({"action":action,"installation":catalog.installation,"product":catalog.product,
            "publisher":catalog.publisher,"operation":"","revision":0,"previous":null,
            "candidate":candidate,"proposal":""});
        if let Some(s) = state {
            let p = &s.proposal;
            review["operation"] = json!(p.operation);
            review["revision"] = json!(s.revision);
            review["previous"] = json!(catalog.find(&p.from_version)?);
            review["proposal"] = json!(hex(&digest(&serde_json::to_vec(s)?)?));
        }
        let consent = self.control.call("consent", json!({"review":review}))?;
        let ticket = consent["ticket"].as_str().context(x_ide_text::t!("缺少确认摘要"))?;
        if let Some(given) = answer {
            ensure!(ticket == given, x_ide_text::t!("确认对象已改变，请重新查看"));
            return Ok(Some(
                consent["config"]
                    .as_str()
                    .context(x_ide_text::t!("缺少安装配置"))?
                    .as_bytes()
                    .to_vec(),
            ));
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"review":review,"state":state,"ticket":ticket}))?
        );
        Ok(None)
    }
    fn install(&self, path: &Path, answer: Option<&str>) -> Result<()> {
        let data = read(path, LIMIT + (1 << 20) + 128)?;
        let verified = self.candidate(&data)?;
        let item = self.host.registry.find(&verified.manifest().version)?;
        if let Some(config) = self.consent("install", item, None, answer)? {
            // Probe the signed candidate before publishing even the first head.
            ensure!(
                !self.store.join("head").try_exists()?,
                x_ide_text::t!("已有安装，请使用更新")
            );
            let temp = tempfile::Builder::new()
                .prefix("check-")
                .tempdir_in(&self.store)?;
            probe(&verified.stage(&temp.path().join("app"))?)?;
            let installed = self.app.install(&data, &config)?;
            println!("{}", json!({"installed":installed.version}));
        }
        Ok(())
    }
    fn offer(&self, op: &str, path: &Path) -> Result<()> {
        let current = self.host.current(&self.app)?;
        let data = read(path, LIMIT + (1 << 20) + 128)?;
        let catalog = &self.host.registry;
        let v = self.candidate(&data)?;
        let candidate = catalog.find(&v.manifest().version)?;
        let previous = catalog.find(&current.version)?;
        self.control.call(
            "compatible",
            json!({"previous":previous,"candidate":candidate}),
        )?;
        self.app.offer(op, &data, permissions(candidate)?)?;
        self.update(op, false, None)
    }
    fn update(&self, op: &str, rollback: bool, answer: Option<&str>) -> Result<()> {
        let s = self.app.read(op)?;
        let p = &s.proposal;
        self.host.registry.check(p)?;
        let candidate = self.host.registry.find(&p.to_version)?;
        let action = if rollback { "rollback" } else { "apply" };
        let Some(config) = self.consent(action, candidate, Some(&s), answer)? else {
            return Ok(());
        };
        ensure!(
            !matches!(s.phase, Phase::Restored) && (rollback || s.phase != Phase::Committed),
            x_ide_text::t!("操作已经结束")
        );
        self.host
            .grant
            .set(Grant {
                proposal: p.clone(),
                rollback,
                config,
            })
            .map_err(|_| anyhow::anyhow!(x_ide_text::t!("重复确认")))?;
        let outcome = self.control.call(
            "execute",
            json!({"operation":op,"revision":s.revision,"rollback":rollback}),
        );
        if let Some(why) = self.host.failure.get() {
            eprintln!("{}", x_ide_text::t!("启动检查：{1}", why));
        }
        let journey = outcome.context(x_ide_text::t!("结果未确认，请重新查看操作，勿重复提交"))?;
        let actual = self.app.read(op)?;
        ensure!(
            actual.proposal == *p && journey["state"]["revision"] == actual.revision,
            x_ide_text::t!("更新回执已过期")
        );
        let current = self.host.current(&self.app)?;
        println!(
            "{}",
            json!({"phase":actual.phase,"revision":actual.revision,"actions":journey["actions"],"version":current.version})
        );
        if !rollback && actual.phase == Phase::Restored {
            bail!("{}", x_ide_text::t!("候选版本未能启用，已恢复版本 {1}", current.version));
        }
        ensure!(
            actual.phase
                == if rollback {
                    Phase::Restored
                } else {
                    Phase::Committed
                },
            x_ide_text::t!("未提交目标版本，请查看当前状态")
        );
        Ok(())
    }
}

fn run() -> Result<ExitCode> {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let help: &str = x_ide_text::t!("x-install inspect FILE | install FILE TICKET | current | run [ARGS...]\nx-install offer OP FILE | review OP [rollback] | apply OP TICKET | rollback OP TICKET\n先核对 inspect、offer 或 review 的输出，确认后再传入对应的 ticket。");
    if args.len() == 1 && matches!(args[0].to_str(), Some("--help" | "-h")) {
        println!("{help}");
        return Ok(ExitCode::SUCCESS);
    }
    ensure!(!args.is_empty(), "{help}");
    let app = Session::open()?;
    if let Some((cmd, rest)) = args.split_first() {
        if cmd == "run" {
            let launch = app.host.current(&app.app)?;
            let code = command(&launch.path, &work_dir(&app.store)?)
                .args(rest)
                .status()?
                .code()
                .context(x_ide_text::t!("应用异常终止"))?;
            return Ok(ExitCode::from(
                u8::try_from(code).context(x_ide_text::t!("应用返回码超出范围"))?,
            ));
        }
    }
    let args: Vec<_> = args
        .iter()
        .map(|a| a.to_str().context(x_ide_text::t!("需要 Unicode 参数")))
        .collect::<Result<_>>()?;
    match args.as_slice() {
        ["inspect", path] => app.install(Path::new(path), None)?,
        ["install", path, ticket] => app.install(Path::new(path), Some(ticket))?,
        ["offer", op, path] => app.offer(op, Path::new(path))?,
        ["review", op] => app.update(op, false, None)?,
        ["review", op, "rollback"] => app.update(op, true, None)?,
        ["apply", op, ticket] => app.update(op, false, Some(ticket))?,
        ["rollback", op, ticket] => app.update(op, true, Some(ticket))?,
        ["current"] => {
            let l = app.host.current(&app.app)?;
            println!("{}", json!({"version":l.version, "slot":l.slot}));
        }
        _ => bail!("{help}"),
    }
    Ok(ExitCode::SUCCESS)
}
fn main() -> ExitCode {
    x_ide_text::set(x_ide_text::system());
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{}", x_ide_text::t!("X 安装：{1}", format!("{e:#}")));
            ExitCode::FAILURE
        }
    }
}
