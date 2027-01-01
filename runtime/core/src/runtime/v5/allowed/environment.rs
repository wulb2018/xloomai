//! 由宿主按授权交付的不可变快照。没有任何读取进程全局环境的回退路径。
use super::*;
use std::ffi::{OsStr, OsString};
use x_files::{RawCode, Retry, Source};

const DIRECTORIES: [&str; 5] = ["home", "temp", "config", "data", "cache"];

/// 一份授权的启动参数与目录。参数不含宿主命令行。
#[derive(Clone)]
pub struct Startup {
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
}

/// 嵌入者在启动时提供的值。未列出的字段拒绝访问，列出但为 None 表示已授权且缺失。
#[derive(Default, Clone)]
pub struct Environment {
    pub startup: Option<Startup>,
    pub variables: Vec<(OsString, Option<OsString>)>,
    pub directories: Vec<(String, Option<PathBuf>)>,
    pub version: Option<String>,
}

#[cfg(unix)]
fn same(a: &OsStr, b: &OsStr) -> bool {
    a == b
}

#[cfg(windows)]
fn same(a: &OsStr, b: &OsStr) -> bool {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CompareStringOrdinal(
            a: *const u16,
            na: i32,
            b: *const u16,
            nb: i32,
            ignore_case: i32,
        ) -> i32;
    }
    let a: Vec<_> = a.encode_wide().collect();
    let b: Vec<_> = b.encode_wide().collect();
    // 名称的两个缓冲区在调用期间有效。只接受明确相等。
    unsafe { CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1) == 2 }
}

fn valid(name: &OsStr) -> bool {
    !name.is_empty()
        && !name
            .as_encoded_bytes()
            .iter()
            .any(|b| matches!(b, 0 | b'='))
}

fn check_names<T>(items: &[(OsString, T)]) -> Result<(), String> {
    for (i, (name, _)) in items.iter().enumerate() {
        if !valid(name) || items[..i].iter().any(|(k, _)| same(k, name)) {
            return Err("an environment variable name is invalid or duplicated".into());
        }
    }
    Ok(())
}

pub(super) fn check(env: &Environment) -> Result<(), String> {
    check_names(&env.variables)?;
    for (i, (name, path)) in env.directories.iter().enumerate() {
        if !DIRECTORIES.contains(&name.as_str())
            || env.directories[..i].iter().any(|(k, _)| k == name)
            || path.as_ref().is_some_and(|p| !p.is_absolute())
        {
            return Err(
                "a granted directory name is invalid or duplicated, or its path is not complete"
                    .into(),
            );
        }
    }
    if env.startup.as_ref().is_some_and(|s| !s.cwd.is_absolute()) {
        return Err("the startup directory must be an absolute path".into());
    }
    Ok(())
}

impl Runtime {
    /// 独立授权子进程环境，替换继承项，不从其他依赖或运行时补值。
    pub fn allow_program_with_environment(
        &self,
        strand: &str,
        key: &str,
        path: &std::path::Path,
        variables: Vec<(OsString, OsString)>,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant programs".into());
        }
        check_names(&variables)?;
        let program = Program::open(path)?.with_environment(variables)?;
        self.install_allowed(
            strand,
            key,
            What::Program(Arc::new(program), None),
            false,
            wait,
        )
    }

    /// 按实例和依赖放行。撤权与同键替换使用本地授权机制。
    pub fn allow_environment(
        &self,
        strand: &str,
        key: &str,
        env: Environment,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant startup information of this computer".into());
        }
        check(&env)?;
        self.install_allowed(strand, key, What::Environment(Arc::new(env)), false, wait)
    }
}

#[cfg(unix)]
fn put(o: &mut Output, s: &OsStr) {
    use std::os::unix::ffi::OsStrExt;
    o.u32(0).record(|o| {
        o.bytes(s.as_bytes());
    });
}

#[cfg(windows)]
fn put(o: &mut Output, s: &OsStr) {
    use std::os::windows::ffi::OsStrExt;
    o.u32(1).record(|o| {
        o.u32(s.encode_wide().count() as u32);
        for unit in s.encode_wide() {
            o.0.extend(unit.to_le_bytes())
        }
    });
}

fn name(input: &mut Input<'_>) -> Option<OsString> {
    let tag = input.count()?;
    let size = input.count()?;
    let mut inner = Input::new(input.take(size)?);
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        (tag == 0).then(|| inner.bytes().map(OsString::from_vec))?
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        if tag != 1 {
            return None;
        }
        let bytes = inner.count()?.checked_mul(2)?;
        let units: Vec<_> = inner
            .take(bytes)?
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect();
        Some(OsString::from_wide(&units))
    }
}

#[derive(Clone, Copy)]
enum Error {
    Invalid,
    Denied,
    Missing,
    TooLarge,
}
use Error::*;

impl Error {
    fn write(self, op: &'static str) -> Vec<u8> {
        let mut o = Output(vec![1]);
        system::SystemError {
            operation: op,
            source: if matches!(self, Denied) {
                Source::Policy
            } else {
                Source::Library
            },
            raw: RawCode::Absent,
            bytes: None,
            outcome_known: true,
            retry: Retry::No,
        }
        .write(&mut o, |o| match self {
            Invalid => system::other(o, "invalid_argument"),
            Denied => system::choice(o, 4),
            Missing => system::choice(o, 0),
            TooLarge => system::choice(o, 6),
        });
        o.0
    }
}

impl Environment {
    fn snapshot(&self, input: &mut Input<'_>, out: &mut Output, limit: usize) -> Result<(), Error> {
        let n = input.count().ok_or(Invalid)?;
        if n > limit / 64 {
            return Err(TooLarge);
        }
        let mut names = Vec::new();
        for _ in 0..n {
            let key = name(input).filter(|s| valid(s)).ok_or(Invalid)?;
            names.push(key);
        }
        let startup = self.startup.as_ref().ok_or(Denied)?;
        let mut variables = Vec::new();
        for key in names {
            let (_, value) = self
                .variables
                .iter()
                .find(|(k, _)| same(k, &key))
                .ok_or(Denied)?;
            variables.push((key, value));
        }
        // 重复请求同一个值可放大输出。在复制任何值之前核对整体上限。
        let mut left = limit.checked_sub(13).ok_or(TooLarge)?;
        let mut charge = |s: &OsStr| -> Result<(), Error> {
            // Windows 的原始单元至多占 WTF-8 长度的两倍。
            let factor = if cfg!(windows) { 2 } else { 1 };
            let bytes = s.len().saturating_mul(factor).saturating_add(12);
            left = left.checked_sub(bytes).ok_or(TooLarge)?;
            Ok(())
        };
        charge(startup.cwd.as_os_str())?;
        for arg in &startup.args {
            charge(arg)?
        }
        for (key, value) in &variables {
            charge(key)?;
            if let Some(v) = value {
                charge(v)?
            }
        }
        left.checked_sub(n.saturating_mul(5)).ok_or(TooLarge)?;
        out.record(|o| {
            o.u32(startup.args.len() as u32);
            for arg in &startup.args {
                put(o, arg)
            }
            o.list(&variables, |o, (key, v)| {
                put(o, key);
                o.option(v, |o, s| put(o, s));
            });
            put(o, startup.cwd.as_os_str());
        });
        Ok(())
    }

    fn invoke(&self, member: usize, data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
        let mut input = Input::new(data);
        let mut out = Output(vec![0]);
        match member {
            0 => self.snapshot(&mut input, &mut out, limit)?,
            1 => {
                let key = input.string().ok_or(Invalid)?;
                if !DIRECTORIES.contains(&key.as_str()) {
                    return Err(Invalid);
                }
                let (_, path) = self
                    .directories
                    .iter()
                    .find(|(k, _)| k == &key)
                    .ok_or(Denied)?;
                let path = path.as_ref().ok_or(Missing)?;
                put(&mut out, path.as_os_str());
            }
            2 => {
                out.string(self.version.as_deref().ok_or(Denied)?);
            }
            _ => return Err(Invalid),
        }
        if out.0.len() > limit {
            return Err(TooLarge);
        }
        Ok(out.0)
    }
}

impl Call<'_> {
    pub(super) async fn environment(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Environment(env) = &site.what else {
            return Err("invalid environment grant".into());
        };
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let codec = &Contract::Environment.abi().1;
        let data = codec.encode(input, mem)?;
        let op = ["os.snapshot", "os.directory", "os.version"][member];
        let response = env
            .invoke(member, &data, codec.byte_limit())
            .unwrap_or_else(|e| e.write(op));
        if self.interrupted() || !turn.accepts(self.undo) {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(Reply::Done(response))
    }
}
