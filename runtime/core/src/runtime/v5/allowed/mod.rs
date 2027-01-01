//! 用户放行的文件夹和程序（spec/fs.md）。放行就是来了一个提供方，收回就是它走了，每次放行有自己的编号。
use super::*;
use crate::program::Program;
use bytes::{Input, Output};
use codec::{Codec, Slot};
use std::sync::OnceLock;
use tokio::sync::Semaphore;
use x_files::Folder;
use x_xir::wire::Decl;
mod drain;
mod streams;
use drain::Gate;
pub use drain::LocalDrain;
pub(super) use drain::Turn;
pub use streams::{Console, Stdio, Zone};
mod environment;
pub use environment::{Environment, Startup};
mod events;
mod files;
pub use events::EventWake;
mod native;
pub use native::NativeAdapter;
mod readers;
pub(in crate::runtime) use readers::counts as reader_counts;
pub use readers::objects::endpoint::{Network, NetworkPort, Service};
pub use readers::objects::gui::{Browser, Desktop};
pub use readers::objects::ipc::{LocalPort, ViewObject, ViewPolicy};
pub use readers::objects::jobs::{JobPolicy, JobSupervisor};
pub use readers::objects::media::{
    CaptureTarget, Captured, Consent, Media, MediaBudget, MediaOutput, MediaPortal, Pixels,
};
pub use readers::objects::vault::Identity;
pub use readers::objects::voice::{
    Audio, InputHost, InputPolicy, Recognizer, Shortcut, Speech, SpeechService,
};
pub(super) use readers::{Delivery, Readers};
mod programs;
mod system;
mod system_program;

/// 一次放行同时做几件事，别的排队。
const AT_ONCE: u32 = 8;

/// 用户放行给一个依赖的东西，见 [`Runtime::allow`]。
pub enum Allow {
    /// 一个文件夹，能不能写。
    Folder { dir: PathBuf, can_write: bool },
    /// 一个程序的完整路径。
    Program(PathBuf),
    /// 同 `Folder`，std.os 的 Files、Directory、Changes 也能用。权限不比 std.fs.Folder 多：
    /// 不能建链接、改权限、彻底删除。
    Place { dir: PathBuf, can_write: bool },
    /// 同 `Program`，std.os.Sessions 也能用，可以发信号。
    Tool(PathBuf),
    /// 宿主自己的标准输入输出，给 std.cli.Terminal 和 std.system.Console。
    Stdio(Arc<Stdio>),
    /// 启动参数、当前目录和列出来的环境变量。
    Environment(Environment),
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Files,
    Directory,
    Changes,
    Sessions,
    Links,
    Supervisor,
    Gui,
    Browser,
    Diagnostics,
    Maintenance,
    Camera,
    Ports,
    Printer,
    Compute,
    Graphics,
    Discovery,
    Inspector,
    Launcher,
    MediaOutput,
    Media,
    VoiceInput,
    Speech,
    Audio,
    Administration,
    Credentials,
    Identity,
    Views,
    Server,
    Tcp,
    Udp,
    Listener,
    Resolver,
    Console,
    Terminal,
    Clock,
    Environment,
    Events,
    Native,
    Folder,
    Program,
}

type Abi = (x_xir::Unit, Codec);

/// 放行按资源种类管理，参数与返回布局跟随调用方实际声明的依赖。
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Contract {
    Files,
    Directory,
    Changes,
    Sessions,
    Links,
    Supervisor,
    Gui,
    Browser,
    Diagnostics,
    Maintenance,
    Camera,
    Ports,
    Printer,
    Compute,
    Graphics,
    Discovery,
    Inspector,
    Launcher,
    MediaOutput,
    Media,
    VoiceInput,
    Speech,
    Audio,
    Administration,
    Credentials,
    Identity,
    Views,
    Server,
    Tcp,
    Udp,
    Listener,
    Resolver,
    Console,
    Terminal,
    Clock,
    Environment,
    Events,
    Readers,
    Folder,
    SystemFolder,
    Program,
    SystemProgram,
}

impl Kind {
    fn of(iface: &IfaceInfo) -> Option<Self> {
        Contract::of(iface).map(Contract::kind)
    }
    fn noun(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Files => "file object",
            Self::Directory => "directory entry",
            Self::Changes => "directory watch",
            Self::Sessions => "program session",
            Self::Links => "Links",
            Self::Supervisor => "Supervisor",
            Self::Gui => "Gui",
            Self::Browser => "Browser",
            Self::Diagnostics => "Diagnostics",
            Self::Maintenance => "Maintenance",
            Self::Camera => "Camera",
            Self::Ports => "Ports",
            Self::Printer => "Printer",
            Self::Compute => "Compute",
            Self::Graphics => "Graphics",
            Self::Discovery => "Discovery",
            Self::Inspector => "Inspector",
            Self::Launcher => "Launcher",
            Self::MediaOutput => "MediaOutput",
            Self::Media => "Media",
            Self::VoiceInput => "VoiceInput",
            Self::Speech => "Speech",
            Self::Audio => "Audio",
            Self::Administration => "Administration",
            Self::Credentials => "Credentials",
            Self::Identity => "Identity",
            Self::Views => "Views",
            Self::Server => "Server",
            Self::Tcp => "Tcp",
            Self::Udp => "Udp",
            Self::Listener => "Listener",
            Self::Resolver => "Resolver",
            Self::Console => "standard stream",
            Self::Terminal => "terminal",
            Self::Clock => "clock",
            Self::Environment => "startup environment",
            Self::Events => "event queue",
            Self::Native => "native adapter",
            Self::Program => "program",
        }
    }
    fn iface(self) -> &'static str {
        match self {
            Self::Environment => "std.os.Environment@1",
            Self::Files => "std.os.Files@1",
            Self::Directory => "std.os.Directory@1",
            Self::Changes => "std.os.Changes@1",
            Self::Sessions => "std.os.Sessions@1",
            Self::Links => "std.ipc.Links@1",
            Self::Supervisor => "std.jobs.Supervisor@1",
            Self::Gui => "std.gui.Native@1",
            Self::Browser => "std.web.Browser@1",
            Self::Diagnostics => "std.admin.Diagnostics@1",
            Self::Maintenance => "std.admin.Maintenance@1",
            Self::Camera => "std.devices.Camera@1",
            Self::Ports => "std.devices.Ports@1",
            Self::Printer => "std.devices.Printer@1",
            Self::Compute => "std.graphics.Compute@1",
            Self::Graphics => "std.graphics.Graphics@1",
            Self::Discovery => "std.devices.Discovery@1",
            Self::Inspector => "std.admin.Inspector@1",
            Self::Launcher => "std.slots.Launcher@1",
            Self::MediaOutput => "std.media.Output@1",
            Self::Media => "std.media.Media@1",
            Self::VoiceInput => "std.voice.Input@1",
            Self::Speech => "std.voice.Speech@1",
            Self::Audio => "std.voice.Audio@1",
            Self::Administration => "std.vault.Administration@1",
            Self::Credentials => "std.vault.Credentials@1",
            Self::Identity => "std.vault.Identity@1",
            Self::Views => "std.ipc.Views@1",
            Self::Server => "std.net.Server@1",
            Self::Tcp => "std.net.Tcp@1",
            Self::Udp => "std.net.Udp@1",
            Self::Listener => "std.net.Listener@1",
            Self::Resolver => "std.net.Resolver@1",
            Self::Console => "std.system.Console@1",
            Self::Terminal => "std.cli.Terminal@1",
            Self::Clock => "std.system.Clock@1",
            Self::Events => "std.system.Events@1",
            Self::Native => "NativeApi@1",
            Self::Folder => "std.fs.Folder@1, std.system.Folder@1 or std.system.Readers@1",
            Self::Program => "std.process.Program@1 or std.system.Program@1",
        }
    }
}

impl Contract {
    const ALL: [Self; 42] = [
        Self::Files,
        Self::Directory,
        Self::Changes,
        Self::Sessions,
        Self::Links,
        Self::Supervisor,
        Self::Gui,
        Self::Browser,
        Self::Diagnostics,
        Self::Maintenance,
        Self::Camera,
        Self::Ports,
        Self::Printer,
        Self::Compute,
        Self::Graphics,
        Self::Discovery,
        Self::Inspector,
        Self::Launcher,
        Self::MediaOutput,
        Self::Media,
        Self::VoiceInput,
        Self::Speech,
        Self::Audio,
        Self::Administration,
        Self::Credentials,
        Self::Identity,
        Self::Views,
        Self::Server,
        Self::Tcp,
        Self::Udp,
        Self::Listener,
        Self::Resolver,
        Self::Clock,
        Self::Console,
        Self::Terminal,
        Self::Environment,
        Self::Events,
        Self::Readers,
        Self::Folder,
        Self::SystemFolder,
        Self::Program,
        Self::SystemProgram,
    ];

    fn kind(self) -> Kind {
        match self {
            Self::Environment => Kind::Environment,
            Self::Files => Kind::Files,
            Self::Directory => Kind::Directory,
            Self::Changes => Kind::Changes,
            Self::Sessions => Kind::Sessions,
            Self::Links => Kind::Links,
            Self::Supervisor => Kind::Supervisor,
            Self::Gui => Kind::Gui,
            Self::Browser => Kind::Browser,
            Self::Diagnostics => Kind::Diagnostics,
            Self::Maintenance => Kind::Maintenance,
            Self::Camera => Kind::Camera,
            Self::Ports => Kind::Ports,
            Self::Printer => Kind::Printer,
            Self::Compute => Kind::Compute,
            Self::Graphics => Kind::Graphics,
            Self::Discovery => Kind::Discovery,
            Self::Inspector => Kind::Inspector,
            Self::Launcher => Kind::Launcher,
            Self::MediaOutput => Kind::MediaOutput,
            Self::Media => Kind::Media,
            Self::VoiceInput => Kind::VoiceInput,
            Self::Speech => Kind::Speech,
            Self::Audio => Kind::Audio,
            Self::Administration => Kind::Administration,
            Self::Credentials => Kind::Credentials,
            Self::Identity => Kind::Identity,
            Self::Views => Kind::Views,
            Self::Server => Kind::Server,
            Self::Tcp => Kind::Tcp,
            Self::Udp => Kind::Udp,
            Self::Listener => Kind::Listener,
            Self::Resolver => Kind::Resolver,
            Self::Clock => Kind::Clock,
            Self::Console => Kind::Console,
            Self::Terminal => Kind::Terminal,
            Self::Events => Kind::Events,
            Self::Folder | Self::SystemFolder | Self::Readers => Kind::Folder,
            Self::Program | Self::SystemProgram => Kind::Program,
        }
    }

    fn iface(self) -> &'static str {
        match self {
            Self::Environment => "std.os.Environment",
            Self::Files => "std.os.Files",
            Self::Directory => "std.os.Directory",
            Self::Changes => "std.os.Changes",
            Self::Sessions => "std.os.Sessions",
            Self::Links => "std.ipc.Links",
            Self::Supervisor => "std.jobs.Supervisor",
            Self::Gui => "std.gui.Native",
            Self::Browser => "std.web.Browser",
            Self::Diagnostics => "std.admin.Diagnostics",
            Self::Maintenance => "std.admin.Maintenance",
            Self::Camera => "std.devices.Camera",
            Self::Ports => "std.devices.Ports",
            Self::Printer => "std.devices.Printer",
            Self::Compute => "std.graphics.Compute",
            Self::Graphics => "std.graphics.Graphics",
            Self::Discovery => "std.devices.Discovery",
            Self::Inspector => "std.admin.Inspector",
            Self::Launcher => "std.slots.Launcher",
            Self::MediaOutput => "std.media.Output",
            Self::Media => "std.media.Media",
            Self::VoiceInput => "std.voice.Input",
            Self::Speech => "std.voice.Speech",
            Self::Audio => "std.voice.Audio",
            Self::Administration => "std.vault.Administration",
            Self::Credentials => "std.vault.Credentials",
            Self::Identity => "std.vault.Identity",
            Self::Views => "std.ipc.Views",
            Self::Server => "std.net.Server",
            Self::Tcp => "std.net.Tcp",
            Self::Udp => "std.net.Udp",
            Self::Listener => "std.net.Listener",
            Self::Resolver => "std.net.Resolver",
            Self::Console => "std.system.Console",
            Self::Terminal => "std.cli.Terminal",
            Self::Clock => "std.system.Clock",
            Self::Events => "std.system.Events",
            Self::Folder => "std.fs.Folder",
            Self::SystemFolder => "std.system.Folder",
            Self::Readers => "std.system.Readers",
            Self::Program => "std.process.Program",
            Self::SystemProgram => "std.system.Program",
        }
    }
    fn of(iface: &IfaceInfo) -> Option<Self> {
        let mut all = Self::ALL.into_iter();
        all.find(|k| iface.name == k.iface() && iface.major == 1)
    }
    fn abi(self) -> &'static Abi {
        static ENVIRONMENT: OnceLock<Abi> = OnceLock::new();
        static FILES: OnceLock<Abi> = OnceLock::new();
        static SESSIONS: OnceLock<Abi> = OnceLock::new();
        static LINKS: OnceLock<Abi> = OnceLock::new();
        static SUPERVISOR: OnceLock<Abi> = OnceLock::new();
        static GUI: OnceLock<Abi> = OnceLock::new();
        static IDENTITY: OnceLock<Abi> = OnceLock::new();
        static CREDENTIALS: OnceLock<Abi> = OnceLock::new();
        static ADMINISTRATION: OnceLock<Abi> = OnceLock::new();
        static AUDIO: OnceLock<Abi> = OnceLock::new();
        static SPEECH: OnceLock<Abi> = OnceLock::new();
        static VOICEINPUT: OnceLock<Abi> = OnceLock::new();
        static MEDIA: OnceLock<Abi> = OnceLock::new();
        static MEDIAOUTPUT: OnceLock<Abi> = OnceLock::new();
        static LAUNCHER: OnceLock<Abi> = OnceLock::new();
        static CAMERA: OnceLock<Abi> = OnceLock::new();
        static PORTS: OnceLock<Abi> = OnceLock::new();
        static PRINTER: OnceLock<Abi> = OnceLock::new();
        static COMPUTE: OnceLock<Abi> = OnceLock::new();
        static GRAPHICS: OnceLock<Abi> = OnceLock::new();
        static DISCOVERY: OnceLock<Abi> = OnceLock::new();
        static INSPECTOR: OnceLock<Abi> = OnceLock::new();
        static MAINTENANCE: OnceLock<Abi> = OnceLock::new();
        static DIAGNOSTICS: OnceLock<Abi> = OnceLock::new();
        static WEB: OnceLock<Abi> = OnceLock::new();
        static VIEWS: OnceLock<Abi> = OnceLock::new();
        static SERVER: OnceLock<Abi> = OnceLock::new();
        static TCP: OnceLock<Abi> = OnceLock::new();
        static UDP: OnceLock<Abi> = OnceLock::new();
        static LISTENER: OnceLock<Abi> = OnceLock::new();
        static RESOLVER: OnceLock<Abi> = OnceLock::new();
        static CHANGES: OnceLock<Abi> = OnceLock::new();
        static DIRECTORY: OnceLock<Abi> = OnceLock::new();
        static CLOCK: OnceLock<Abi> = OnceLock::new();
        static CONSOLE: OnceLock<Abi> = OnceLock::new();
        static TERMINAL: OnceLock<Abi> = OnceLock::new();
        static EVENTS: OnceLock<Abi> = OnceLock::new();
        static FOLDER: OnceLock<Abi> = OnceLock::new();
        static SYSTEM_FOLDER: OnceLock<Abi> = OnceLock::new();
        static READERS: OnceLock<Abi> = OnceLock::new();
        static SYSTEM_PROGRAM: OnceLock<Abi> = OnceLock::new();
        static PROGRAM: OnceLock<Abi> = OnceLock::new();
        let (abi, text) = match self {
            Self::Environment => (&ENVIRONMENT, include_str!("os-environment.xir")),
            Self::Files => (&FILES, include_str!("os-files.xir")),
            Self::Directory => (&DIRECTORY, include_str!("os-directory.xir")),
            Self::Changes => (&CHANGES, include_str!("os-changes.xir")),
            Self::Sessions => (&SESSIONS, include_str!("os-sessions.xir")),
            Self::Links => (&LINKS, include_str!("ipc-links.xir")),
            Self::Supervisor => (&SUPERVISOR, include_str!("jobs-supervisor.xir")),
            Self::Gui => (&GUI, include_str!("gui-native.xir")),
            Self::Browser => (&WEB, include_str!("web-browser.xir")),
            Self::Diagnostics => (&DIAGNOSTICS, include_str!("admin-diagnostics.xir")),
            Self::Maintenance => (&MAINTENANCE, include_str!("admin-maintenance.xir")),
            Self::Camera => (&CAMERA, include_str!("devices-camera.xir")),
            Self::Ports => (&PORTS, include_str!("devices-ports.xir")),
            Self::Printer => (&PRINTER, include_str!("devices-printer.xir")),
            Self::Compute => (&COMPUTE, include_str!("graphics-compute.xir")),
            Self::Graphics => (&GRAPHICS, include_str!("graphics-surface.xir")),
            Self::Discovery => (&DISCOVERY, include_str!("devices-discovery.xir")),
            Self::Inspector => (&INSPECTOR, include_str!("admin-inspector.xir")),
            Self::Launcher => (&LAUNCHER, include_str!("slots-launcher.xir")),
            Self::MediaOutput => (&MEDIAOUTPUT, include_str!("media-mediaoutput.xir")),
            Self::Media => (&MEDIA, include_str!("media-media.xir")),
            Self::VoiceInput => (&VOICEINPUT, include_str!("voice-voiceinput.xir")),
            Self::Speech => (&SPEECH, include_str!("voice-speech.xir")),
            Self::Audio => (&AUDIO, include_str!("voice-audio.xir")),
            Self::Administration => (&ADMINISTRATION, include_str!("vault-administration.xir")),
            Self::Credentials => (&CREDENTIALS, include_str!("vault-credentials.xir")),
            Self::Identity => (&IDENTITY, include_str!("vault-identity.xir")),
            Self::Views => (&VIEWS, include_str!("ipc-views.xir")),
            Self::Server => (&SERVER, include_str!("net-server.xir")),
            Self::Tcp => (&TCP, include_str!("net-tcp.xir")),
            Self::Udp => (&UDP, include_str!("net-udp.xir")),
            Self::Listener => (&LISTENER, include_str!("net-listener.xir")),
            Self::Resolver => (&RESOLVER, include_str!("net-resolver.xir")),
            Self::Console => (&CONSOLE, include_str!("system-console.xir")),
            Self::Terminal => (&TERMINAL, include_str!("cli-terminal.xir")),
            Self::Clock => (&CLOCK, include_str!("system-clock.xir")),
            Self::Events => (&EVENTS, include_str!("system-events.xir")),
            Self::Folder => (&FOLDER, include_str!("folder.xir")),
            Self::SystemFolder => (&SYSTEM_FOLDER, include_str!("system-folder.xir")),
            Self::Readers => (&READERS, include_str!("system-readers.xir")),
            Self::SystemProgram => (&SYSTEM_PROGRAM, include_str!("system-program.xir")),
            Self::Program => (&PROGRAM, include_str!("program.xir")),
        };
        abi.get_or_init(|| {
            let (unit, diags) = x_xir::check(text);
            assert!(diags.is_empty(), "{diags:?}");
            let codec = Codec::local(&Decl {
                iface: unit.ifaces[0].clone(),
                types: unit.types.clone(),
            });
            (
                unit,
                codec.expect("the granted interface has the wrong layout"),
            )
        })
    }
}

/// 镜像里的接口和类型要和宿主的一致。
pub(super) fn validate(h: &Header, m: &Metadata) -> Result<(), String> {
    let mut parsed = None;
    for iface in h.needs.iter().map(|n| &n.iface) {
        // 同名但版本不符也交给 same_layout 拒绝。混用多个键只解析一次类型表。
        let Some(contract) = Contract::ALL.into_iter().find(|c| c.iface() == iface.name) else {
            continue;
        };
        let (unit, diags) = parsed.get_or_insert_with(|| x_xir::check(&m.info.types));
        if !diags.is_empty() {
            return Err(format!("invalid type table of {}", iface.name));
        }
        same_layout(&contract.abi().0, iface, &unit.types, &[])?;
    }
    Ok(())
}

/// 这种依赖要用户另外放行，没有放行时新版本要了也用不上。
pub(in crate::runtime) fn user_given(iface: &IfaceInfo) -> bool {
    Kind::of(iface).is_some()
}

/// 这种依赖由人放行，说明时怎么称呼。
pub(in crate::runtime) fn granted_noun(iface: &IfaceInfo) -> Option<&'static str> {
    if iface.major == 1 && iface.name.ends_with(".NativeApi") {
        return Some("native adapter");
    }
    let project = || project::provides(iface).then_some("project");
    Kind::of(iface).map(Kind::noun).or_else(project)
}

enum What {
    Links(LocalPort, OnceLock<StrandId>),
    Supervisor(Arc<JobSupervisor>, OnceLock<StrandId>),
    Gui(Arc<readers::objects::gui::Gui>),
    Browser(Arc<readers::objects::gui::Gui>),
    Diagnostics(Arc<crate::admin::Diagnostics>),
    Maintenance(Arc<crate::admin::Maintenance>),
    Camera(Arc<crate::devices::Camera>),
    Ports(Arc<crate::devices::Ports>),
    Printer(Arc<crate::devices::Printer>),
    Compute(Arc<crate::graphics::Compute>),
    Graphics(Arc<crate::graphics::Graphics>),
    Discovery(Arc<crate::devices::Discovery>),
    Inspector(Arc<crate::admin::View>),
    Launcher(Arc<crate::release::launcher::Launcher>),
    MediaOutput(Arc<readers::objects::media::Outlet>),
    Media(Arc<readers::objects::media::Decoder>),
    VoiceInput(Arc<readers::objects::voice::Controls>),
    Speech(Arc<readers::objects::voice::Speech>),
    Audio(Arc<readers::objects::voice::Audio>),
    Administration(Arc<readers::objects::vault::Access>),
    Credentials(Arc<readers::objects::vault::Access>),
    Identity(Identity),
    Views(ViewPolicy, OnceLock<StrandId>),
    Endpoint(Kind, Arc<Network>, OnceLock<StrandId>),
    Sessions(Arc<crate::program::session::Grant>, OnceLock<StrandId>),
    Objects(
        Kind,
        Arc<x_files::objects::Root>,
        OnceLock<StrandId>,
        Option<Arc<OnceLock<()>>>,
    ),
    Console(Arc<streams::Endpoints>),
    Stdio(Arc<Stdio>),
    Clock(streams::Clock),
    Environment(Arc<Environment>),
    Events(events::Events),
    Native(Arc<NativeAdapter>),
    /// 后一个在时，std.os 的文件接口也由它提供。
    Folder(Folder, Option<Arc<x_files::objects::Root>>),
    /// 后一个在时，std.os.Sessions 也由它提供。
    Program(Arc<Program>, Option<Arc<crate::program::session::Grant>>),
}
impl What {
    fn matches(&self, iface: &IfaceInfo) -> bool {
        match self {
            Self::Native(n) => n.matches(iface),
            _ => Kind::of(iface).is_some_and(|k| k == self.kind() || self.also(k)),
        }
    }
    /// 一次放行能满足几种接口时，`kind` 以外的那些。
    fn also(&self, kind: Kind) -> bool {
        match self {
            Self::Folder(_, root) => {
                root.is_some() && matches!(kind, Kind::Files | Kind::Directory | Kind::Changes)
            }
            Self::Program(_, sessions) => sessions.is_some() && kind == Kind::Sessions,
            Self::Stdio(_) => kind == Kind::Console,
            _ => false,
        }
    }
    fn open(allow: Allow) -> Result<Self, String> {
        Ok(match allow {
            Allow::Folder { dir, can_write } => Self::Folder(Folder::open(&dir, can_write)?, None),
            Allow::Program(path) => Self::Program(Arc::new(Program::open(&path)?), None),
            Allow::Place { dir, can_write } => {
                let folder = Folder::open(&dir, can_write)?;
                let rights = x_files::objects::Rights {
                    write: can_write,
                    recycle: can_write,
                    ..Default::default()
                };
                let root = x_files::objects::Root::directory(folder.root(), rights)
                    .map_err(|e| format!("cannot open folder {}: {e}", dir.display()))?;
                Self::Folder(folder, Some(Arc::new(root)))
            }
            Allow::Tool(path) => {
                let grant = crate::program::session::Grant {
                    program: Program::open(&path)?,
                    keys: vec![],
                    signals: true,
                };
                Self::Program(Arc::new(Program::open(&path)?), Some(Arc::new(grant)))
            }
            Allow::Stdio(stdio) => Self::Stdio(stdio),
            Allow::Environment(env) => {
                environment::check(&env)?;
                Self::Environment(Arc::new(env))
            }
        })
    }
    fn kind(&self) -> Kind {
        match self {
            Self::Folder(..) => Kind::Folder,
            Self::Environment(_) => Kind::Environment,
            Self::Links(..) => Kind::Links,
            Self::Supervisor(..) => Kind::Supervisor,
            Self::Gui(..) => Kind::Gui,
            Self::Browser(..) => Kind::Browser,
            Self::Diagnostics(..) => Kind::Diagnostics,
            Self::Maintenance(..) => Kind::Maintenance,
            Self::Camera(..) => Kind::Camera,
            Self::Ports(..) => Kind::Ports,
            Self::Printer(..) => Kind::Printer,
            Self::Compute(..) => Kind::Compute,
            Self::Graphics(..) => Kind::Graphics,
            Self::Discovery(..) => Kind::Discovery,
            Self::Inspector(..) => Kind::Inspector,
            Self::Launcher(..) => Kind::Launcher,
            Self::MediaOutput(..) => Kind::MediaOutput,
            Self::Media(..) => Kind::Media,
            Self::VoiceInput(..) => Kind::VoiceInput,
            Self::Speech(..) => Kind::Speech,
            Self::Audio(..) => Kind::Audio,
            Self::Administration(..) => Kind::Administration,
            Self::Credentials(..) => Kind::Credentials,
            Self::Identity(..) => Kind::Identity,
            Self::Views(..) => Kind::Views,
            Self::Endpoint(k, ..) | Self::Objects(k, ..) => *k,
            Self::Sessions(..) => Kind::Sessions,
            Self::Console(_) => Kind::Console,
            Self::Stdio(_) => Kind::Terminal,
            Self::Clock(_) => Kind::Clock,
            Self::Events(_) => Kind::Events,
            Self::Native(_) => Kind::Native,
            Self::Program(..) => Kind::Program,
        }
    }
    fn place(&self) -> String {
        match self {
            Self::Folder(f, _) => f.place(),
            Self::Environment(_) => "std.os.Environment@1".into(),
            Self::Supervisor(..) => self.kind().iface().into(),
            Self::Gui(..)
            | Self::Browser(..)
            | Self::Diagnostics(..)
            | Self::Maintenance(..)
            | Self::Camera(..)
            | Self::Ports(..)
            | Self::Printer(..)
            | Self::Compute(..)
            | Self::Graphics(..)
            | Self::Discovery(..)
            | Self::Inspector(..)
            | Self::Launcher(..)
            | Self::MediaOutput(..)
            | Self::Media(..)
            | Self::VoiceInput(..)
            | Self::Speech(..)
            | Self::Audio(..)
            | Self::Administration(..)
            | Self::Credentials(..)
            | Self::Identity(..) => self.kind().iface().into(),
            Self::Links(..) | Self::Views(..) => self.kind().iface().into(),
            Self::Endpoint(k, ..) | Self::Objects(k, ..) => k.iface().into(),
            Self::Sessions(..) => Kind::Sessions.iface().into(),
            Self::Console(_) => "std.system.Console@1".into(),
            Self::Stdio(_) => "the standard streams".into(),
            Self::Clock(_) => "std.system.Clock@1".into(),
            Self::Events(_) => "std.system.Events@1".into(),
            Self::Native(n) => n.name().into(),
            Self::Program(p, _) => p.place(),
        }
    }
}

struct Grant {
    strand: String,
    key: String,
    /// 不是人放行的，见 [`Runtime::provide_basics`]。
    basic: bool,
    site: Arc<Site>,
}

pub(super) struct Site {
    id: StrandId,
    what: What,
    turns: Arc<Semaphore>,
    gate: Arc<Gate>,
}

impl Site {
    fn new(what: What, gate: Arc<Gate>) -> Arc<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1 << 62);
        Arc::new(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            gate,
            what,
            turns: Arc::new(Semaphore::new(AT_ONCE as usize)),
        })
    }
    pub(super) fn revoke_endpoint(&self) {
        self.turns.close();
        self.gate.readers.revoke();
    }
}

#[derive(Default)]
pub(in crate::runtime) struct Allowed {
    sites: Vec<Grant>,
    basics: bool,
}

impl Allowed {
    /// 不用放行就有的接口。
    pub(in crate::runtime) fn basic(&self, iface: &IfaceInfo) -> bool {
        self.basics && matches!(Kind::of(iface), Some(Kind::Clock | Kind::Events))
    }
    /// 线织入时备好它用到的这类接口。换版本以后接着用同一个，计时不会从头开始。
    pub(in crate::runtime) fn prepare(&mut self, strand: &str, needs: &[Need]) {
        for need in needs {
            if !self.basic(&need.iface) || self.find(strand, &need.key).is_some() {
                continue;
            }
            let what = match Kind::of(&need.iface) {
                Some(Kind::Clock) => What::Clock(streams::Clock::shared()),
                _ => match events::Events::new() {
                    Ok((events, _)) => What::Events(events),
                    Err(_) => continue,
                },
            };
            let gate = Arc::new(Gate::new(what.place()));
            if let What::Events(events) = &what {
                events.start(&gate);
            }
            self.sites.push(Grant {
                strand: strand.into(),
                key: need.key.clone(),
                basic: true,
                site: Site::new(what, gate),
            });
        }
    }
    pub(super) fn endpoints(&self) -> Vec<Arc<Site>> {
        self.sites
            .iter()
            .filter(|g| matches!(g.site.what, What::Endpoint(..)))
            .map(|g| g.site.clone())
            .collect()
    }
    // 只在还有后台工作时保留旧代。外部的复核凭据不影响回收。
    fn prune(&mut self) {
        self.sites.retain(|g| !g.site.gate.drained());
    }
    fn find(&self, strand: &str, key: &str) -> Option<&Grant> {
        self.sites
            .iter()
            .find(|g| g.strand == strand && g.key == key && !g.site.gate.closed())
    }
    /// 这个依赖现在由哪一次放行提供。
    pub(in crate::runtime) fn serves(&self, strand: &str, need: &Need) -> Option<StrandId> {
        let hit = self.find(strand, &need.key)?;
        if !hit.site.gate.open() {
            return None;
        }
        hit.site.what.matches(&need.iface).then_some(hit.site.id)
    }
    /// 放行给这根线的文件夹。
    fn folders(&self, strand: &Strand, undo: bool) -> Vec<Arc<Site>> {
        self.sites
            .iter()
            .filter(|g| {
                g.strand == strand.name
                    && matches!(g.site.what, What::Folder(..))
                    // 只读对象、文件对象的依赖不能给程序额外提供工作目录。
                    && !strand.needs.iter().any(|n| {
                        n.key == g.key
                            && !matches!(
                                Contract::of(&n.iface),
                                None | Some(Contract::Folder | Contract::SystemFolder)
                            )
                    })
                    && Call::bound(strand, &g.key).is_none_or(|id| id == g.site.id)
                    && g.site.gate.accepts(undo)
            })
            .map(|g| g.site.clone())
            .collect()
    }
}

/// 放行了但是用不上的原因。
enum Unused {
    /// 还没有这根线，或者它没有这个依赖。以后的版本可能有。
    Absent(String),
    Unfit(String),
}
impl Unused {
    fn why(self) -> String {
        match self {
            Self::Absent(why) | Self::Unfit(why) => why,
        }
    }
}

impl Inner {
    /// 能不能把它放行给这个依赖。
    fn takes(&self, strand: &str, key: &str, what: &What) -> Result<(), Unused> {
        let kind = what.kind();
        let mut all = self.strands.values();
        let f = all.find(|f| !f.retired && f.name == strand);
        let f = f.ok_or_else(|| Unused::Absent(format!("there is no strand {strand}")))?;
        let need = f.needs.iter().find(|n| n.key == key);
        let need =
            need.ok_or_else(|| Unused::Absent(format!("{strand} has no dependency {key}")))?;
        let iface = &need.iface;
        if !what.matches(iface) {
            return Err(Unused::Unfit(format!(
                "dependency {key} of {strand} is {}@{}, but the grant is for {} ({})",
                iface.name,
                iface.major,
                kind.noun(),
                kind.iface()
            )));
        }
        if !f.waits() {
            return Err(Unused::Unfit(format!(
                "the image of {strand} has an old format; build it again"
            )));
        }
        if let (What::Native(adapter), Some(metadata)) = (what, &f.plan.native) {
            adapter.check(iface, metadata).map_err(Unused::Unfit)?;
        }
        Ok(())
    }
    /// 线拆掉了，没有新版本替它：它的依赖 `needs` 以外、提前记下的都不要了。
    pub(in crate::runtime) fn forget_early(&mut self, strand: &str, needs: &[Need]) {
        let mut rest = self.strands.values();
        if !rest.any(|f| !f.retired && f.name == strand) {
            let has = |g: &Grant| needs.iter().any(|n| n.key == g.key);
            for g in &self.allowed.sites {
                if g.strand == strand && !has(g) {
                    g.site.gate.forget_early();
                }
            }
            self.allowed.prune();
        }
    }
    /// 宿主自己的数据，在放行的文件夹里也不给线。
    fn own_places(&self) -> Vec<PathBuf> {
        let store = self.store.as_ref().map(|s| s.dir().to_owned());
        let versions = self.versions.iter().flat_map(|v| v.files());
        versions.chain(store).collect()
    }
}

impl Runtime {
    /// 把一个文件夹或者程序放行给全名是 `strand` 的线的依赖 `key`。换上新版本以后仍然有效。
    /// 同一个依赖已经放行过的，先收回，见 [`Runtime::disallow`]。
    /// `early` 时允许现在还没有这个依赖，先记下，等换成有它的版本。
    /// 织入以前不检查有没有这根线，织入以后用 [`Runtime::unused_allowed`] 查。
    pub fn allow(
        &self,
        strand: &str,
        key: &str,
        allow: Allow,
        early: bool,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: the test runtime cannot grant folders and programs; weave a fake provider instead".into());
        }
        self.install_allowed(strand, key, What::open(allow)?, early, wait)
    }

    /// 以后织入的线直接能用 std.system 的 Clock 和 Events：只计时、只在线内传消息，碰不到外面。
    /// 别的线提供了同名的键时用那根线的。测试时钟下没有作用。
    pub fn provide_basics(&self) {
        self.st().allowed.basics = !self.clock.is_virtual();
    }

    fn install_allowed(
        &self,
        strand: &str,
        key: &str,
        what: What,
        early: bool,
        wait: Duration,
    ) -> Result<(), String> {
        let mut replaced = false;
        loop {
            let mut st = self.st();
            st.allowed.prune();
            if !st.strands.is_empty() {
                match st.takes(strand, key, &what) {
                    Err(Unused::Absent(_)) if early => {}
                    fits => fits.map_err(Unused::why)?,
                }
            }
            if let Some(g) = st.allowed.find(strand, key) {
                if replaced || !g.site.gate.leave() {
                    return Err(format!(
                        "{strand}.{key} is being revoked or was replaced by another grant"
                    ));
                }
                let site = g.site.clone();
                drop(st);
                let start = Instant::now();
                self.finish_local(&site, wait)
                    .confirm(strand, key, wait, start)?;
                replaced = true;
                continue;
            }
            let gate = Arc::new(Gate::new(what.place()));
            if let What::Events(events) = &what {
                events.start(&gate);
            }
            st.allowed.sites.push(Grant {
                strand: strand.into(),
                key: key.into(),
                basic: false,
                site: Site::new(what, gate),
            });
            break;
        }
        self.wakeups.notify();
        Ok(())
    }

    /// 没有用上的放行：线的全名和原因。`all` 是连现在还没有这根线、这个依赖的也算上。
    pub fn unused_allowed(&self, all: bool) -> Vec<(String, String)> {
        let st = self.st();
        let mut unused = vec![];
        for g in &st.allowed.sites {
            if !g.site.gate.open() || g.basic {
                continue;
            }
            let kind = g.site.what.kind();
            let woven = st.strands.values().any(|f| f.name == g.strand);
            let why = match st.takes(&g.strand, &g.key, &g.site.what) {
                Ok(()) => continue,
                // 可能是以后才插入的线。
                Err(_) if !woven && st.manage.plugins.expected() => continue,
                Err(Unused::Absent(_)) if !all => continue,
                Err(e) => e.why(),
            };
            let why = format!("unused {} grant: {why}", kind.noun());
            unused.push((g.strand.clone(), why));
        }
        unused
    }
}

/// 一次调用的结果。
enum Reply {
    /// 按布局写给线的字节。
    Done(Vec<u8>),
    Cancelled,
    /// 线自己写错了，要断线。
    Broken(String),
}
impl Reply {
    fn text(s: &str) -> Self {
        let mut out = Output::default();
        out.string(s);
        Self::Done(out.0)
    }
}

pub(super) enum Binding {
    Builtin(Arc<Site>, Contract),
    Native(Arc<Site>, IfaceInfo),
}

impl Call<'_> {
    /// 这个依赖现在是用户放行的东西时，返回它。
    pub(super) fn allowed(&self, port: usize) -> Option<Binding> {
        let key = self.vm.spec.needs.get(port)?;
        let st = self.vm.st();
        let strand = st.strands.get(&self.vm.id)?;
        let id = Self::bound(strand, key)?;
        let grant = st.allowed.sites.iter().find(|g| g.site.id == id)?;
        let need = strand.needs.iter().find(|n| n.key == *key)?;
        let site = &grant.site;
        if !site.gate.accepts(self.undo) || !site.what.matches(&need.iface) {
            return None;
        }
        match &site.what {
            What::Native(_) => Some(Binding::Native(site.clone(), need.iface.clone())),
            _ => Some(Binding::Builtin(site.clone(), Contract::of(&need.iface)?)),
        }
    }

    pub(super) async fn use_allowed(
        &mut self,
        binding: Binding,
        port: usize,
        member: usize,
        args: usize,
        ret: usize,
        act: bool,
    ) -> Result<u64, String> {
        let (site, contract) = match binding {
            Binding::Builtin(site, c) => (site, c),
            Binding::Native(site, iface) => {
                let What::Native(adapter) = &site.what else {
                    return Err("the native grant does not match".into());
                };
                adapter.check(&iface, &self.vm.spec)?;
                return self.call_native(&site, member, args, ret, act).await;
            }
        };
        let codec = &contract.abi().1;
        let Some((input, output)) = codec.calls.get(member).filter(|_| !act) else {
            return Err(format!("{} has no such member", contract.iface()));
        };
        let mem = guard::copy_in(args, input.size).ok_or("invalid argument address")?;
        let reply = match contract {
            Contract::Supervisor => self.jobs(site, member, input, mem).await?,
            Contract::Gui | Contract::Browser => self.gui(site, member, input, mem).await?,
            Contract::Diagnostics => self.diagnose(site, member, input, mem).await?,
            Contract::Maintenance => self.maintain(site, member, input, mem).await?,
            Contract::Camera => self.channel(site, member, input, mem).await?,
            Contract::Ports => self.channel(site, member, input, mem).await?,
            Contract::Printer => self.printer(site, member, input, mem).await?,
            Contract::Compute => self.compute(site, member, input, mem).await?,
            Contract::Graphics => self.channel(site, member, input, mem).await?,
            Contract::Discovery => self.discover(site, member, input, mem).await?,
            Contract::Inspector => self.inspect(site, member, input, mem).await?,
            Contract::Launcher => self.launcher(site, member, input, mem).await?,
            Contract::MediaOutput => self.media_output(site, member, input, mem).await?,
            Contract::Media => self.media(site, member, input, mem).await?,
            Contract::VoiceInput => self.voice_input(site, member, input, mem).await?,
            Contract::Speech => self.speech(site, member, input, mem).await?,
            Contract::Audio => self.channel(site, member, input, mem).await?,
            Contract::Administration => self.administration(site, member, input, mem).await?,
            Contract::Credentials => self.credentials(site, member, input, mem).await?,
            Contract::Identity => self.identity(site, member, input, mem).await?,
            Contract::Links | Contract::Views => {
                self.ipc(site, contract, member, input, mem).await?
            }
            Contract::Server
            | Contract::Tcp
            | Contract::Udp
            | Contract::Listener
            | Contract::Resolver => self.endpoint(site, contract, member, input, mem).await?,
            Contract::Sessions => self.sessions(site, member, input, mem).await?,
            Contract::Environment => self.environment(site, member, input, mem).await?,
            Contract::Files | Contract::Directory | Contract::Changes => {
                self.objects(site, contract, member, input, mem).await?
            }
            Contract::Clock | Contract::Console => {
                self.stream_or_clock(site, contract, member, input, mem)
                    .await?
            }
            Contract::Terminal => self.terminal(site, member, input, mem).await?,
            Contract::Events => self.events(site, member, input, mem).await?,
            Contract::Readers => self.reader(site, member, input, mem).await?,
            Contract::Folder | Contract::SystemFolder => {
                self.files(site, contract, member, input, mem).await?
            }
            Contract::Program | Contract::SystemProgram => {
                self.run_program(site, contract, member, input, mem).await?
            }
        };
        match reply {
            Reply::Done(data) => {
                copy_out(ret, &codec.decode(output, data, &self.temp)?)?;
                Ok(0)
            }
            Reply::Cancelled => Ok(1),
            Reply::Broken(why) => {
                let why = format!("dependency {}: {why}", self.vm.spec.needs[port]);
                self.vm.fault(why.clone());
                Err(why)
            }
        }
    }

    /// 排队，取消或者收回时为空。
    async fn turn(&mut self, site: &Site) -> Option<Turn> {
        let turn = site.turns.clone().acquire_owned();
        let permit = self.stop.until(turn).await?.ok()?;
        site.gate
            .enter(self.undo, Arc::new(self.stop.child(None)), Some(permit))
    }
}
