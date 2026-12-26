use super::*;
use crate::program::{Call, Failure, Program};
use x_files::objects::WorkingDirectory;
/// A direct native invocation. Command means an audited, fully resolved
/// command, not a request to parse shell text. No inherited environment.
#[derive(Clone, Copy)]
pub struct Launch<'a> {
    pub executable: &'a Path,
    pub directory: &'a Path,
    pub args: &'a [String],
    pub timeout_ms: u32,
    pub background: bool,
    /// Positive trusted policy decision for this exact argv and native tool.
    pub reviewed_foreground: bool,
}
pub struct Completion {
    pub code: i32,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
    pub truncated: bool,
}
pub(super) struct Prepared {
    pub(super) scope: Scope,
    program: Program,
    cwd: WorkingDirectory,
    _image: File,
    #[cfg(windows)]
    _parent: WorkingDirectory,
}
impl Launch<'_> {
    pub(super) fn prepare(&self, kind: Provider) -> io::Result<Prepared> {
        let op = match kind {
            Provider::Program => "run-program",
            Provider::Command => "run-command",
            #[allow(unreachable_patterns)]
            _ => return Err(deny()),
        };
        let path = self.executable;
        if self.background
            || !self.reviewed_foreground
            || !path.is_absolute()
            || !(1..=3600000).contains(&self.timeout_ms)
            || self.args.len() > 1024
            || self
                .args
                .iter()
                .any(|v| v.contains('\0') || v.len() > 32768)
            || self.args.iter().map(String::len).sum::<usize>() > 131072
        {
            return Err(deny());
        }
        let dir = Root::directory(self.directory, Default::default())?;
        let directory = folder(&dir, self.directory)?;
        let cwd = dir.working_directory(self.directory)?;
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        let parent = {
            use std::os::windows::fs::OpenOptionsExt;
            let p = path.parent().ok_or_else(deny)?;
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                || path
                    .file_name()
                    .ok_or_else(deny)?
                    .to_string_lossy()
                    .contains(':')
            {
                return Err(deny());
            }
            options.share_mode(1).custom_flags(0x00200000);
            Root::directory(p, Default::default())?.working_directory(p)?
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let mut file = options.open(path)?;
        let meta = file.metadata()?;
        const MAX_IMAGE: u64 = 128 << 20;
        if !meta.is_file() || meta.len() > MAX_IMAGE {
            return Err(deny());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(deny());
            }
        }
        let id = identity(x_files::objects::file_identity(&file)?, meta.created()?)?;
        let mut data = Vec::new();
        Read::by_ref(&mut file)
            .take(MAX_IMAGE + 1)
            .read_to_end(&mut data)?;
        if data.len() as u64 != meta.len() {
            return Err(deny());
        }
        let hash = sha256::hex(&data);
        #[cfg(windows)]
        let (image, run) = (file, path.to_owned());
        #[cfg(unix)]
        let (image, run) = sealed(&file, &data)?;
        let program = Program::open(&run)
            .and_then(|p| p.with_environment(vec![]))
            .map_err(|_| deny())?;
        let scope = Scope {
            provider: kind,
            operation: op,
            capability: "native-foreground-v1",
            object: digest(json!([
                id,
                sha256::hex(path.as_os_str().as_encoded_bytes()),
                hash
            ])),
            directory: Some(directory),
            limits: json!([
                "direct",
                "empty-env",
                "null-stdin",
                self.timeout_ms,
                digest(json!(self.args)),
                hash
            ]),
            display: path.to_owned(),
        };
        Ok(Prepared {
            scope,
            program,
            cwd,
            _image: image,
            #[cfg(windows)]
            _parent: parent,
        })
    }
}
#[cfg(unix)]
fn sealed(original: &File, data: &[u8]) -> io::Result<(File, PathBuf)> {
    use std::os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::MetadataExt,
    };
    if !data.starts_with(b"\x7fELF") || original.metadata()?.mode() & 0o6000 != 0 {
        return Err(deny());
    }
    // Check execute access on the source object (including noexec mounts).
    // No fallback to an editable pathname if the kernel lacks these calls.
    let access = unsafe {
        libc::syscall(
            libc::SYS_faccessat2,
            original.as_raw_fd(),
            c"".as_ptr(),
            libc::X_OK,
            libc::AT_EMPTY_PATH | libc::AT_EACCESS,
        )
    };
    if access != 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe {
        libc::memfd_create(
            c"x-approved".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: memfd_create returned a new owned descriptor.
    let mut image = unsafe { File::from_raw_fd(fd) };
    image.write_all(data)?;
    let flags = libc::F_SEAL_WRITE | libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL;
    if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, flags) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((image, PathBuf::from(format!("/proc/self/fd/{fd}"))))
}
impl Book {
    pub fn run(&self, n: i64, s: &Subject<'_>, l: &Launch<'_>) -> io::Result<Completion> {
        self.validate(s)?;
        let p = l.prepare(self.provider)?;
        let flight = self.enter(n, s, &p.scope)?;
        let report = p.program.run_named(
            Call {
                args: l.args.to_vec(),
                folder: Some(p.cwd.path().to_owned()),
                input: vec![],
                limit: Duration::from_millis(l.timeout_ms.into()),
            },
            &flight.stop,
            Some(l.executable),
        );
        if report.detail.wait_error.is_some() {
            self.lock()?.ledger.failed = true;
            return Err(io::Error::other("child wait failed"));
        }
        if self.lock()?.ledger.state.items[n as usize - 1]
            .withdrawn
            .is_some()
        {
            return Err(deny());
        }
        match report.result {
            Ok(o) => Ok(Completion {
                code: o.code,
                out: o.out,
                err: o.err,
                truncated: o.is_cut,
            }),
            Err(Failure::Timeout) => Err(ErrorKind::TimedOut.into()),
            Err(Failure::Denied(_)) => Err(deny()),
            Err(Failure::Failed(e)) => Err(io::Error::other(e)),
        }
    }
}
