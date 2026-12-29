//! Where this program keeps its sessions and the projects, chats and data on its desk.
//! A delivered program shares the desk it was made on, so nothing is copied or split.
//! On any other machine its origin matches no desk and it stays on its own.
use std::{
    env, fs,
    hash::{BuildHasher, Hasher, RandomState},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::SystemTime,
};

const ORIGIN: &str = "origin.txt";
const MANIFEST: u64 = 64 << 20;

pub struct Place {
    /// Session state, browser profile and build areas. Never shared by two programs.
    pub root: PathBuf,
    /// Projects, chats, access settings and application data.
    pub desk: PathBuf,
    /// The application packed into this executable.
    pub app: Option<String>,
}

impl Place {
    /// The folder that holds the desk and every program's session around it.
    pub fn home(&self) -> &Path {
        self.desk.parent().unwrap_or(&self.root)
    }

    /// Delivered programs live beside the desk they came from.
    pub fn shelf(&self) -> PathBuf {
        self.desk.with_file_name("软件")
    }
}

pub struct Identity {
    pub app: String,
    pub origin: Option<String>,
}

pub fn base() -> PathBuf {
    env::var_os("X_STUDIO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("USERPROFILE").unwrap()).join("xloom-studio"))
}

pub fn here() -> &'static Place {
    static PLACE: OnceLock<Place> = OnceLock::new();
    PLACE.get_or_init(|| locate(&base(), env::current_exe().ok().as_deref()))
}

pub fn label(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

fn token(bytes: Vec<u8>) -> Option<String> {
    String::from_utf8(bytes)
        .ok()
        .filter(|s| s.len() == 32 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

/// The release this program carries, packed in or unpacked beside it. None in the IDE.
pub fn release() -> Option<serde_json::Value> {
    let exe = env::current_exe().ok()?;
    let raw = if crate::package::embedded(&exe) {
        crate::package::member(&exe, "release.json", MANIFEST).ok()?
    } else {
        fs::read(exe.with_file_name("release.json")).ok()?
    };
    serde_json::from_slice(&raw).ok()
}

/// Read what a delivered file claims to be. Members are checked against its index.
pub fn identity(exe: &Path) -> Option<Identity> {
    if !crate::package::embedded(exe) {
        return None;
    }
    let raw = crate::package::member(exe, "release.json", MANIFEST).ok()?;
    let release: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    Some(Identity {
        app: release["name"].as_str().filter(|s| label(s))?.to_owned(),
        origin: crate::package::member(exe, ORIGIN, 64).ok().and_then(token),
    })
}

pub fn origin(desk: &Path) -> Option<String> {
    let file = desk.join(ORIGIN);
    if fs::metadata(&file).ok()?.len() != 32 {
        return None;
    }
    token(fs::read(file).ok()?)
}

/// Name a desk once. The value only tells desks apart and grants nothing.
pub fn mark(desk: &Path) -> std::io::Result<()> {
    if origin(desk).is_some() {
        return Ok(());
    }
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let random = || RandomState::new().build_hasher().finish();
    let seed = format!("{} {} {now:?}", random(), random());
    let digest = x_runtime::release::digest(seed.as_bytes()).map_err(std::io::Error::other)?;
    let name: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    let file = desk.join(ORIGIN);
    match fs::File::create_new(&file) {
        Ok(mut f) => f.write_all(name.as_bytes()).and_then(|()| f.sync_all()),
        // Another window may have named it first. Never replace an existing name.
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

fn owner(base: &Path, name: &str) -> Option<PathBuf> {
    let isolated = fs::read_dir(base.join("installed"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path());
    std::iter::once(base.to_owned())
        .chain(isolated)
        .find(|root| origin(&root.join("desk")).as_deref() == Some(name))
}

fn locate(base: &Path, exe: Option<&Path>) -> Place {
    let alone = |root: PathBuf, app| Place {
        desk: root.join("desk"),
        root,
        app,
    };
    let Some(exe) = exe else {
        return alone(base.to_owned(), None);
    };
    let packed = crate::package::embedded(exe);
    if !packed && !exe.with_file_name("release.json").is_file() {
        return alone(base.to_owned(), None);
    }
    let identity = identity(exe);
    if let Some(Identity {
        app,
        origin: Some(name),
    }) = &identity
    {
        if let Some(home) = owner(base, name) {
            return Place {
                root: home.join("runtime").join(app),
                desk: home.join("desk"),
                app: Some(app.clone()),
            };
        }
    }
    alone(
        base.join("installed")
            .join(exe.file_stem().unwrap_or_default()),
        identity.map(|i| i.app),
    )
}
