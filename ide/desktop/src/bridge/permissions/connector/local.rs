//! Bind the request to locked local inputs. Never persist arguments or credentials.
use super::{json, why, Result, Value, STALE, WAIT};
use std::{
    cell::RefCell,
    fs::File,
    io::{self, Read},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, UNIX_EPOCH},
};
use x_files::objects::{file_identity, Root, WorkingDirectory};
use x_mcp::{Binding, Config, How, ReapStatus, Server, Snapshot, Transport};
use x_runtime::{
    consent::{Connector, Tool},
    release::{digest, inspect},
};

pub(super) enum Failure {
    Denied,
    Uncertain,
}

fn hash(data: &[u8]) -> Result<String> {
    Ok(digest(data)
        .map_err(why)?
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
struct Locked {
    _folder: WorkingDirectory,
    file: File,
    sum: String,
}
impl Locked {
    fn read(path: &Path, limit: u64) -> Result<(Self, Vec<u8>)> {
        let parent = path.parent().ok_or(STALE)?;
        let folder = Root::directory(parent, Default::default())
            .map_err(why)?
            .working_directory(parent)
            .map_err(why)?;
        let file = File::options()
            .read(true)
            .share_mode(1)
            .custom_flags(0x00200000)
            .open(path)
            .map_err(why)?;
        let meta = file.metadata().map_err(why)?;
        if !meta.is_file() || meta.file_attributes() & 0x400 != 0 || meta.len() > limit {
            return Err(STALE.into());
        }
        let mut bytes = Vec::new();
        (&file)
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(why)?;
        if bytes.len() as u64 != meta.len() {
            return Err(STALE.into());
        }
        Ok((
            Self {
                file,
                _folder: folder,
                sum: hash(&bytes)?,
            },
            bytes,
        ))
    }
}
pub(super) struct Plan {
    pub project: String,
    pub publisher: String,
    pub source: String,
    pub purpose: String,
    pub details: Value,
    pub target: String,
    pub arguments: Value,
    pub method: String,
    config: Config,
    held: [Locked; 3],
    environment: String,
}
fn label(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 128
        && v.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
}
// Mirror runtime/mcp/src/process.rs PASS on Windows. WebView and launcher
// variables that never reach the service must not invalidate an approval.
// Bind names, presence, and exact native values, including empty values.
fn context() -> Result<String> {
    const INHERITED: &[&str] = &[
        "PATH",
        "HOME",
        "USER",
        "LOGNAME",
        "SHELL",
        "TERM",
        "LANG",
        "LC_ALL",
        "TMPDIR",
        "TEMP",
        "TMP",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_HOME",
        "XDG_RUNTIME_DIR",
        // Windows
        "SystemRoot",
        "SystemDrive",
        "windir",
        "ComSpec",
        "PATHEXT",
        "USERNAME",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "APPDATA",
        "LOCALAPPDATA",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "CommonProgramFiles",
        "PUBLIC",
        "OS",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        // 联网时跟着用户的代理和证书走
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "NODE_EXTRA_CA_CERTS",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
    ];
    let mut bytes = std::env::current_dir()
        .map_err(why)?
        .into_os_string()
        .into_encoded_bytes();
    for key in INHERITED {
        bytes.push(0);
        bytes.extend_from_slice(key.as_bytes());
        if let Some(value) = std::env::var_os(key) {
            bytes.push(b'=');
            bytes.extend_from_slice(value.as_encoded_bytes());
        }
    }
    hash(&bytes)
}
impl Plan {
    pub fn read(root: &Path, raw: &str, address: &str) -> Result<Self> {
        let [project, provider, model, stamp, _, source, name, method, args, _]: [String; 10] =
            serde_json::from_str(raw).map_err(why)?;
        if !label(&project) || !label(&name) || !label(&method) || args.len() > 65536 {
            return Err(STALE.into());
        }
        let arguments: Value = serde_json::from_str(&args).map_err(why)?;
        if !arguments.is_object() {
            return Err(STALE.into());
        }
        let desk = root.join("desk");
        let (saved, _) =
            Locked::read(&desk.join("apps").join(format!("{project}.json")), 64 << 20)?;
        let (settings, bytes) = Locked::read(&desk.join("mcp.json"), 8 << 20)?;
        if saved.sum != source || settings.sum != stamp {
            return Err(STALE.into());
        }
        let data: Value = serde_json::from_slice(&bytes).map_err(why)?;
        let entry = &data["mcpServers"][&name];
        let command = entry["command"].as_str().ok_or(STALE)?;
        let argv: Vec<String> = entry
            .get("args")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(why)?
            .unwrap_or_default();
        let exe = Path::new(command);
        if !entry
            .as_object()
            .ok_or(STALE)?
            .keys()
            .all(|k| matches!(k.as_str(), "command" | "args"))
            || !exe.is_absolute()
            || command.as_bytes().get(1) != Some(&b':')
            || command[2..].contains(':')
            || !exe
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
            || argv.len() > 128
            || argv.iter().map(String::len).sum::<usize>() > 16384
            || std::iter::once(command)
                .chain(argv.iter().map(String::as_str))
                .any(|v| {
                    v.contains("${key}")
                        || v.chars().any(|c| {
                            c.is_control()
                                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                        })
                })
        {
            return Err(STALE.into());
        }
        // The image hash of a script host says nothing about the program it loads.
        // Exclude common hosts even before asking the operator to check the rest.
        let stem = exe
            .file_stem()
            .and_then(|v| v.to_str())
            .ok_or(STALE)?
            .to_ascii_lowercase();
        if stem.starts_with("python")
            || matches!(
                stem.as_str(),
                "pwsh"
                    | "powershell"
                    | "powershell_ise"
                    | "cmd"
                    | "bash"
                    | "sh"
                    | "wsl"
                    | "cscript"
                    | "wscript"
                    | "node"
                    | "deno"
                    | "bun"
                    | "ruby"
                    | "perl"
                    | "py"
                    | "java"
                    | "javaw"
                    | "dotnet"
                    | "rundll32"
                    | "mshta"
                    | "x"
                    | "xhost"
                    | "xtest"
            )
        {
            return Err("脚本宿主与解释器需逐次确认。".into());
        }
        let drive = [command.as_bytes()[0] as u16, 58, 92, 0];
        // DRIVE_FIXED. Never inspect a mapped network program to prepare an offer.
        if unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(drive.as_ptr()) } != 3 {
            return Err(STALE.into());
        }
        let (image, code) = Locked::read(exe, 128 << 20)?;
        if !code.starts_with(b"MZ") || inspect(&code).map_err(|_| STALE)?.library {
            return Err(STALE.into());
        }

        let canonical = exe.canonicalize().map_err(why)?;
        if canonical.starts_with(root.canonicalize().map_err(why)?)
            || canonical
                .to_str()
                .and_then(|s| s.strip_prefix(r"\\?\"))
                .is_none_or(|s| !s.eq_ignore_ascii_case(&command.replace('/', r"\")))
        {
            return Err(STALE.into());
        }
        let birth = image
            .file
            .metadata()
            .and_then(|m| m.created())
            .map_err(why)?
            .duration_since(UNIX_EPOCH)
            .map_err(why)?
            .as_nanos()
            .to_string();
        let id = file_identity(&image.file).map_err(why)?;
        let environment = context()?;
        let target = hash(
            &serde_json::to_vec(&json!([
                stamp,
                id,
                birth,
                image.sum,
                command,
                argv,
                hash(args.as_bytes())?,
                environment
            ]))
            .map_err(why)?,
        )?;
        let details = json!({"server":name,"tool":method,"command":command,"argv":argv,"image":image.sum,"args":arguments,"target":target,"model":model,"app":project,"address":address});
        let purpose = format!(
            "{project} · {address} 的 {model} 查询 {name}/{method} · {command} · {target} · "
        );
        let config = Config {
            name,
            how: How::Stdio {
                command: command.into(),
                args: argv,
                env: vec![],
            },
        };
        Ok(Self {
            project,
            publisher: format!("{source}/{provider}"),
            source,
            purpose,
            details,
            target,
            arguments,
            method,
            config,
            held: [settings, saved, image],
            environment,
        })
    }

    // A versioned digest covers the entire declaration, including unknown extensions.
    pub fn tool<'a>(&'a self, declaration: &'a str) -> Tool<'a> {
        Tool {
            server: &self.config.name,
            credential_generation: 1,
            target: &self.target,
            transport: "stdio-digest-v1",
            name: &self.method,
            declaration: declaration.as_bytes(),
            verified: true,
            sensitive: false,
        }
    }
    pub fn connect(&self) -> std::result::Result<Live<'_>, Failure> {
        if context().map_err(|_| Failure::Denied)? != self.environment {
            return Err(Failure::Denied);
        }
        let num = |s: &str| {
            u64::from_str_radix(&s[..16], 16)
                .map(|n| n.max(1))
                .map_err(|_| Failure::Denied)
        };
        let binding = Binding {
            target: num(&self.target)?,
            configuration: num(&self.held[0].sum)?,
        };
        let server =
            Server::start_bound(&self.config, binding, WAIT).map_err(|_| Failure::Uncertain)?;
        let checked = (|| {
            let snapshot = server.snapshot(&self.method, WAIT).map_err(|_| STALE)?;
            if snapshot.transport() != Transport::Stdio
                || snapshot.binding() != binding
                || snapshot.declaration().len() > 1 << 20
            {
                return Err(STALE.to_string());
            }
            let value: Value = serde_json::from_slice(snapshot.declaration()).map_err(why)?;
            let a = &value["annotations"];
            // Hints can only exclude a tool. Trust requires separate user approval.
            if a["readOnlyHint"] != true
                || a["openWorldHint"] != false
                || a["destructiveHint"] != false
                || value["inputSchema"]["type"] != "object"
            {
                return Err("缺少只读、封闭且无破坏性的工具声明。".into());
            }
            Ok((hash(snapshot.declaration())?, snapshot))
        })();
        match checked {
            Ok((declaration, snapshot)) => Ok(Live {
                plan: self,
                server,
                declaration,
                snapshot: RefCell::new(Some(snapshot)),
            }),
            Err(_) => {
                reap(&server)?;
                Err(Failure::Denied)
            }
        }
    }
}
fn reap(server: &Server) -> std::result::Result<(), Failure> {
    let ticket = server.abort_and_reap();
    loop {
        match ticket.wait(WAIT) {
            ReapStatus::Pending => continue,
            ReapStatus::Reaped(_) => return Ok(()),
            ReapStatus::Uncertain => return Err(Failure::Uncertain),
        }
    }
}
pub(super) struct Live<'a> {
    plan: &'a Plan,
    server: Server,
    pub declaration: String,
    snapshot: RefCell<Option<Snapshot>>,
}
impl Live<'_> {
    pub fn close(self) -> std::result::Result<(), Failure> {
        reap(&self.server)
    }
}
fn deny() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}
impl Connector for Live<'_> {
    fn inspect(&self, name: &str, args: &Value) -> io::Result<Tool<'_>> {
        if name != self.plan.method
            || args != &self.plan.arguments
            || self.snapshot.borrow().is_none()
        {
            return Err(deny());
        }
        Ok(self.plan.tool(&self.declaration))
    }
    fn dispatch(
        &self,
        expected: Tool<'_>,
        args: &Value,
        cancel: &dyn Fn() -> bool,
    ) -> io::Result<Value> {
        if self.inspect(expected.name, args)? != expected || cancel() {
            return Err(deny());
        }
        let ticket = self.snapshot.borrow_mut().take().ok_or_else(deny)?;
        let server = &self.server;
        thread::scope(|scope| {
            let (tx, rx) = mpsc::channel();
            let worker = scope.spawn(move || {
                let _ = tx.send(server.call_once(ticket, args.clone(), WAIT));
            });
            let result = loop {
                if cancel() {
                    break Err(deny());
                }
                match rx.recv_timeout(Duration::from_millis(20)) {
                    Ok(reply) => break reply.map_err(|_| deny()),
                    Err(mpsc::RecvTimeoutError::Disconnected) => break Err(deny()),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            };
            let done = reap(server);
            worker.join().map_err(|_| deny())?;
            done.map_err(|_| deny())?;
            result
        })
    }
}
