//! X09 编译期绑定。普通库无额外动态依赖，目录观察单独核对系统依赖和借用。
use crate::{
    child::Stop,
    program::{Call, Program},
    NativeAdapter,
};
use std::{
    ffi::{c_void, CString},
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

mod directory;
mod platform;
pub(crate) use directory::Cancel;

const LIMIT: usize = 8 << 20;
const WORKER: &str = "--x-native-worker-v1";
// 只说明当前可执行文件接入了工作进程协议，不能代替每个实例的授权。
static WORKERS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();

type Bridge =
    unsafe extern "C" fn(*const *mut c_void, usize, *const u8, usize, *mut u8, usize) -> usize;

/// 两种执行方式不能互相回退。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Trusted,
    Worker,
}

/// 宿主从独立信任源取得的批准。digest 覆盖完整 binding.json。
pub struct Approval<'a> {
    pub digest: &'a str,
    pub mode: Mode,
    pub permissions: &'a [&'a str],
    pub worker_timeout: Duration,
}

/// 只由与 C 入口同时生成并审核的 Rust 代码构造。
#[derive(Clone, Copy)]
pub struct Binding {
    digest: &'static str,
    artifact: &'static str,
    mode: Mode,
    permissions: &'static [&'static str],
    symbols: &'static [&'static str],
    capacities: &'static [usize],
    xir: &'static str,
    bridge: Bridge,
}

pub(crate) struct Bound {
    directory: Option<Box<directory::Directory>>,
    binding: Binding,
    worker: Option<Program>,
    timeout: Duration,
}

impl Binding {
    /// # Safety
    /// 限已审核的生成物。必须确保生成的入口、类型及实际库完全对应，
    /// 安装目录与当前可执行文件不可被不可信方修改。worker 需在入口最先分派。
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn new(
        digest: &'static str,
        artifact: &'static str,
        mode: Mode,
        permissions: &'static [&'static str],
        symbols: &'static [&'static str],
        capacities: &'static [usize],
        xir: &'static str,
        bridge: Bridge,
    ) -> Self {
        Self {
            digest,
            artifact,
            mode,
            permissions,
            symbols,
            capacities,
            xir,
            bridge,
        }
    }

    fn file(self) -> Result<(File, PathBuf), String> {
        let ext = if cfg!(windows) { "dll" } else { "so" };
        let path = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name(format!("{}.{ext}", self.artifact));
        let mut f =
            platform::open(&path).map_err(|e| format!("cannot use the binding library: {e}"))?;
        let meta = f.metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() || meta.len() > 64 << 20 {
            return Err("invalid file type or length of the binding library".into());
        }
        let mut bytes = Vec::new();
        Read::by_ref(&mut f)
            .take((64 << 20) + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 != meta.len() || crate::sha256::hex(&bytes) != self.artifact {
            return Err("the digest of the binding library does not match".into());
        }
        Ok((f, path))
    }

    /// 核对批准后构造一次性授权。再由 Runtime::allow_native 指定实例、线和依赖。
    pub fn adapter(self, approval: Approval<'_>) -> Result<NativeAdapter, String> {
        self.authorize(approval, None)
    }

    /// Trusted host grant. The path comes from the embedding application, never X.
    pub fn directory_adapter(
        self,
        approval: Approval<'_>,
        path: &Path,
    ) -> Result<NativeAdapter, String> {
        self.authorize(approval, Some(path))
    }

    fn authorize(
        self,
        approval: Approval<'_>,
        path: Option<&Path>,
    ) -> Result<NativeAdapter, String> {
        if self.mode != approval.mode
            || self.digest != approval.digest
            || self.permissions != approval.permissions
        {
            return Err(
                "the identity, permission or isolation of the binding is not approved".into(),
            );
        }
        if self.symbols.is_empty()
            || self.symbols.len() != self.capacities.len()
            || self.capacities.iter().any(|&c| c > LIMIT)
        {
            return Err("invalid binding entry capacity".into());
        }
        self.file()?;
        let directory = match path {
            Some(root)
                if self.mode == Mode::Trusted && self.permissions == ["directory.observe"] =>
            {
                Some(Box::new(
                    directory::Directory::open(root)
                        .map_err(|e| format!("cannot grant the directory: {e}"))?,
                ))
            }
            None if !self.permissions.contains(&"directory.observe") => None,
            _ => {
                return Err(
                    "watching a directory needs its own approval and a local directory".into(),
                )
            }
        };
        let worker = if self.mode == Mode::Worker {
            if !WORKERS
                .get()
                .is_some_and(|entries| entries.contains(&self.digest))
            {
                return Err("the host did not register this worker process entry".into());
            }
            if approval.worker_timeout.is_zero()
                || approval.worker_timeout > Duration::from_secs(3600)
            {
                return Err("invalid worker process time limit".into());
            }
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            Some(Program::open(&exe)?.with_environment(Vec::new())?)
        } else {
            None
        };
        NativeAdapter::bound(
            self.xir,
            Bound {
                directory,
                binding: self,
                worker,
                timeout: approval.worker_timeout,
            },
        )
    }

    fn call(
        self,
        member: usize,
        input: &[u8],
        scope: Option<(&directory::Directory, &Cancel)>,
    ) -> Result<Vec<u8>, String> {
        let cap = *self
            .capacities
            .get(member)
            .ok_or("undeclared native member")?;
        if input.len() > LIMIT || cap > LIMIT {
            return Err("the adapter buffer is over the limit".into());
        }
        let (file, path) = self.file()?;
        let lib = platform::Library::load(&file, &path)?;
        let _loan = scope
            .map(|(root, cancel)| directory::Loan::enter(&lib, root, cancel))
            .transpose()?;
        let mut pointers = Vec::new();
        for symbol in self.symbols {
            let name = CString::new(*symbol).map_err(|_| "invalid symbol")?;
            pointers.push(lib.symbol(&name)?);
        }
        let mut output = vec![0u8; cap.max(1)];
        // SAFETY: 构造者保证原型。库和参数存活到同步返回，C 侧还会核对精确容量。
        let n = unsafe {
            (self.bridge)(
                pointers.as_ptr(),
                member,
                input.as_ptr(),
                input.len(),
                output.as_mut_ptr(),
                cap,
            )
        };
        if n > cap {
            return Err("the native value has the wrong layout; the result is unknown".into());
        }
        output.truncate(n);
        Ok(output)
    }

    /// 在嵌入宿主 main 最先调用。工作进程只运行一个编译进来的绑定，不接收路径。
    pub fn dispatch_worker(bindings: &[Self]) {
        let mut args = std::env::args_os().skip(1);
        if args.next().as_deref() != Some(std::ffi::OsStr::new(WORKER)) {
            WORKERS.get_or_init(|| {
                bindings
                    .iter()
                    .filter(|b| b.mode == Mode::Worker)
                    .map(|b| b.digest)
                    .collect()
            });
            return;
        }
        let digest = args.next().unwrap_or_default();
        let Some(binding) = bindings
            .iter()
            .find(|b| b.mode == Mode::Worker && digest == b.digest)
        else {
            std::process::exit(64)
        };
        let mut bytes = Vec::new();
        if std::io::stdin()
            .take((LIMIT + 5) as u64)
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() < 4
            || bytes.len() > LIMIT + 4
        {
            std::process::exit(65)
        }
        let member = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        let Ok(data) = binding.call(member, &bytes[4..], None) else {
            std::process::exit(66)
        };
        let mut out = std::io::stdout().lock();
        if out
            .write_all(b"XRB1")
            .and_then(|_| out.write_all(&(data.len() as u32).to_le_bytes()))
            .and_then(|_| out.write_all(&data))
            .and_then(|_| out.flush())
            .is_err()
        {
            std::process::exit(67)
        }
        std::process::exit(0)
    }
}

impl Bound {
    pub(crate) fn cancellation(&self) -> Result<Option<std::sync::Arc<Cancel>>, String> {
        self.directory
            .as_ref()
            .map(|_| Cancel::new().map(std::sync::Arc::new))
            .transpose()
            .map_err(|e| e.to_string())
    }
    pub(crate) fn invoke(
        &self,
        member: usize,
        data: &[u8],
        stop: &Stop,
        cancel: Option<&Cancel>,
    ) -> Result<Vec<u8>, String> {
        if data.len() > LIMIT {
            return Err("the native input is too large; nothing was sent".into());
        }
        let Some(worker) = &self.worker else {
            let scope = match (&self.directory, cancel) {
                (Some(root), Some(cancel)) => Some((root.as_ref(), cancel)),
                (None, None) => None,
                _ => return Err("the directory borrow has no cancel object".into()),
            };
            return self.binding.call(member, data, scope);
        };
        let cap = *self
            .binding
            .capacities
            .get(member)
            .ok_or("undeclared native member")?;
        let mut input = (member as u32).to_le_bytes().to_vec();
        input.extend(data);
        let report = worker.run(
            Call {
                args: vec![WORKER.into(), self.binding.digest.into()],
                folder: None,
                input,
                limit: self.timeout,
            },
            stop,
        );
        if report.detail.started == Some(false) {
            return Err("the native worker process did not start; nothing was sent".into());
        }
        let unknown = "the native worker process stopped or sent an invalid reply; the result is unknown, do not send it again";
        let output = report.result.map_err(|_| unknown)?;
        if output.code != 0
            || output.is_cut
            || !output.out.starts_with(b"XRB1")
            || output.out.len() < 8
            || output.out.len() > 8 + cap
            || report
                .detail
                .stdout
                .is_none_or(|p| p.read != Some(output.out.len() as u64))
            || u32::from_le_bytes(output.out[4..8].try_into().unwrap()) as usize
                != output.out.len() - 8
        {
            return Err(unknown.into());
        }
        Ok(output.out[8..].to_vec())
    }
}
