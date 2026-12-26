//! Per-request decoder process and independent consent-based output authority.
use super::*;
use endpoint::{closed, denied};
use gui::PlatformError;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    time::Instant,
};

#[derive(Clone, Copy)]
pub struct MediaBudget {
    pub bytes: usize,
    pub pixels: usize,
    pub pages: usize,
}
impl MediaBudget {
    fn valid(self) -> bool {
        (1..=67108864).contains(&self.bytes)
            && (1..=16777216).contains(&self.pixels)
            && (1..=10000).contains(&self.pages)
    }
    pub(super) fn request(self, i: &mut Input<'_>) -> ResultIo<Self> {
        let mut b = section(i)?;
        let r = Self {
            bytes: positive(&mut b)?,
            pixels: positive(&mut b)?,
            pages: positive(&mut b)?,
        };
        if !r.valid() {
            return Err(limit());
        }
        Ok(Self {
            bytes: r.bytes.min(self.bytes),
            pixels: r.pixels.min(self.pixels),
            pages: r.pages.min(self.pages),
        })
    }
    pub fn fits(self, w: usize, h: usize) -> bool {
        self.valid() && w > 0 && h > 0 && w <= self.pixels.min(self.bytes / 4) / h
    }
}
fn positive(i: &mut Input<'_>) -> ResultIo<usize> {
    i.i64()
        .and_then(|n| n.try_into().ok())
        .filter(|n| *n > 0)
        .ok_or_else(bad)
}
fn limit() -> io::Error {
    io::Error::other(PlatformError("budget_exceeded"))
}
fn corrupt() -> io::Error {
    io::Error::other(PlatformError("corrupt_media"))
}
pub struct Media {
    pub interpreter: PathBuf,
    pub libraries: PathBuf,
    pub fonts: BTreeMap<String, PathBuf>,
    pub budget: MediaBudget,
    pub timeout: Duration,
}
pub(in crate::runtime::v5::allowed) struct Decoder {
    policy: Media,
    // Only render an exact layout issued by this grant. The last two layouts
    // cover a current view and a pending replacement without unbounded storage.
    issued: Mutex<std::collections::VecDeque<Vec<u8>>>,
}
impl Decoder {
    fn run(&self, member: usize, data: Vec<u8>, stop: &Stop) -> ResultIo<Vec<u8>> {
        if member == 4 {
            let n = data.len().checked_sub(28).ok_or_else(bad)?;
            if !self
                .issued
                .lock()
                .map_err(|_| closed())?
                .iter()
                .any(|layout| layout == &data[..n])
            {
                return Err(denied());
            }
        }
        let reply = self.policy.run(member, data, stop)?;
        if member == 3 && !stop.stopped() {
            let mut issued = self.issued.lock().map_err(|_| closed())?;
            if issued.len() == 2 {
                issued.pop_front();
            }
            issued.push_back(reply[1..].to_vec());
        }
        Ok(reply)
    }
}
impl Runtime {
    pub fn allow_media(
        &self,
        strand: &str,
        key: &str,
        policy: Media,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual()
            || !policy.budget.valid()
            || policy.timeout.is_zero()
            || policy.timeout > Duration::from_secs(120)
            || !policy.interpreter.is_absolute()
            || !policy.interpreter.is_file()
            || !policy.libraries.is_absolute()
            || !policy.libraries.is_dir()
            || policy.fonts.len() > 64
            || policy.fonts.iter().any(|(k, v)| {
                k.is_empty()
                    || k.len() > 128
                    || !v.is_absolute()
                    || !v.is_file()
                    || v.metadata().map_or(true, |m| m.len() > 67108864)
            })
        {
            return Err("媒体授权参数或受信路径无效".into());
        }
        self.install_allowed(
            strand,
            key,
            What::Media(Arc::new(Decoder {
                policy,
                issued: Mutex::default(),
            })),
            false,
            wait,
        )
    }
}
#[cfg(windows)]
fn contain(child: &std::process::Child) -> ResultIo<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    // The worker waits on stdin until assigned. Keep the job alive through reaping.
    unsafe {
        let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let handle = OwnedHandle::from_raw_handle(h);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_PROCESS_MEMORY
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        info.BasicLimitInformation.ActiveProcessLimit = 1;
        info.ProcessMemoryLimit = 512 << 20;
        if SetInformationJobObject(
            h,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(h, child.as_raw_handle()) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(handle)
    }
}
impl Media {
    fn run(&self, member: usize, mut data: Vec<u8>, stop: &Stop) -> ResultIo<Vec<u8>> {
        let len = data.len().checked_sub(28).ok_or_else(bad)?;
        let b = self.budget.request(&mut Input::new(&data[len..]))?;
        data.truncate(len);
        if len > b.bytes + 4096 && member != 4 || len > 2 * b.bytes + 4096 {
            return Err(limit());
        }
        let mut cfg = serde_json::to_vec(&(b.bytes, b.pixels, b.pages, &self.fonts, member))?;
        cfg.push(b'\n');
        if stop.stopped() {
            return Err(closed());
        }
        let start = Instant::now();
        let mut cmd = Command::new(&self.interpreter);
        cmd.env_clear()
            .current_dir(&self.libraries)
            .args([
                "-ISB",
                "-c",
                include_str!("../../../../../../desktop/media.py"),
            ])
            .arg(&self.libraries)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
            if let Some(root) = std::env::var_os("SystemRoot") {
                cmd.env("SystemRoot", root);
            }
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            // Only async-signal-safe calls between fork and exec.
            unsafe {
                cmd.pre_exec(|| {
                    let bound = libc::rlimit {
                        rlim_cur: 512 << 20,
                        rlim_max: 512 << 20,
                    };
                    if libc::setrlimit(libc::RLIMIT_AS, &bound) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        let mut child = cmd.spawn()?;
        #[cfg(windows)]
        let _job = contain(&child).inspect_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
        })?;
        let mut input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let max = if member == 3 {
            b.bytes.min(4800000) * 2 + 128
        } else {
            b.bytes + 128
        };
        std::thread::scope(|scope| {
            let writer =
                scope.spawn(move || input.write_all(&cfg).and_then(|_| input.write_all(&data)));
            let reader = scope.spawn(move || {
                let mut buf = Vec::new();
                output.take(max as u64 + 1).read_to_end(&mut buf)?;
                Ok::<_, io::Error>(buf)
            });
            let status = loop {
                if stop.stopped() || start.elapsed() >= self.timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(if stop.stopped() {
                        closed()
                    } else {
                        io::ErrorKind::TimedOut.into()
                    });
                }
                match child.try_wait() {
                    Ok(Some(s)) => break s,
                    Ok(None) => std::thread::sleep(Duration::from_millis(4)),
                    Err(e) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(e);
                    }
                }
            };
            let result = reader.join().map_err(|_| closed())??;
            if result.len() > max {
                return Err(limit());
            }
            match status.code() {
                Some(0) => {}
                Some(2) => return Err(limit()),
                Some(3) => return Err(io::Error::other(PlatformError("password_required"))),
                Some(4) => return Err(io::ErrorKind::Unsupported.into()),
                _ => return Err(corrupt()),
            }
            writer.join().map_err(|_| closed())??;
            if result.first() != Some(&0) {
                return Err(corrupt());
            }
            Ok(result)
        })
    }
}
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureTarget {
    Own(i64),
    Desktop(Vec<u8>),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Consent {
    pub target: CaptureTarget,
    pub generation: i64,
    pub operation: i64,
}
pub struct Captured {
    pub consent: Consent,
    pub pixels: Pixels,
    pub protected: bool,
    /// The portal must invalidate this on revocation, generation change or protection.
    pub valid: Arc<AtomicBool>,
}
pub struct Pixels {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}
/// Trusted embedding boundary. Verify actual consent, foreground ownership and
/// display identity before capture. Never fall back to another target. Persist
/// print operation IDs in the spooler before submission, including across restarts.
pub trait MediaPortal: Send + Sync {
    fn capture(
        &self,
        request: &Consent,
        budget: MediaBudget,
        stopped: &dyn Fn() -> bool,
    ) -> ResultIo<Captured>;
    fn print(
        &self,
        operation: i64,
        page: Option<(usize, usize)>,
        image: Pixels,
        stopped: &dyn Fn() -> bool,
    ) -> ResultIo<()>;
}
pub struct MediaOutput {
    pub portal: Arc<dyn MediaPortal>,
    pub own: bool,
    pub desktop: bool,
    pub print: bool,
    pub budget: MediaBudget,
}
pub(in crate::runtime::v5::allowed) struct Outlet {
    owner: OnceLock<StrandId>,
    policy: MediaOutput,
    used: Mutex<BTreeSet<(usize, i64, i64)>>,
}
impl Runtime {
    pub fn allow_media_output(
        &self,
        strand: &str,
        key: &str,
        policy: MediaOutput,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() || !policy.budget.valid() {
            return Err("输出授权无效".into());
        }
        self.install_allowed(
            strand,
            key,
            What::MediaOutput(Arc::new(Outlet {
                owner: OnceLock::new(),
                policy,
                used: Mutex::default(),
            })),
            false,
            wait,
        )
    }
}
impl Outlet {
    fn claim(&self, token: (usize, i64, i64)) -> ResultIo<()> {
        let mut used = self.used.lock().map_err(|_| closed())?;
        if used.len() >= 65536 {
            return Err(limit());
        }
        if !used.insert(token) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(())
    }
    fn execute(&self, member: usize, data: &[u8], turn: &mut Turn) -> ResultIo<Vec<u8>> {
        let policy = &self.policy;
        let mut i = Input::new(data);
        let mut out = Output(vec![0]);
        let stopped = || turn.stop.stopped();
        if stopped() {
            return Err(closed());
        }
        if member == 0 {
            let mut consent = section(&mut i)?;
            let n = data.len().checked_sub(28).ok_or_else(bad)?;
            let budget = policy.budget.request(&mut i)?;
            let (tag, mut detail) = case(&mut consent)?;
            let target = match tag {
                0 if policy.own => CaptureTarget::Own(positive(&mut detail)? as i64),
                1 if policy.desktop => {
                    let len = detail
                        .count()
                        .filter(|n| (1..=256).contains(n))
                        .ok_or_else(bad)?;
                    CaptureTarget::Desktop(detail.take(len).ok_or_else(bad)?.to_vec())
                }
                _ => return Err(denied()),
            };
            let request = Consent {
                target,
                generation: positive(&mut consent)? as i64,
                operation: positive(&mut consent)? as i64,
            };
            self.claim((member, request.generation, request.operation))?;
            let shot = policy.portal.capture(&request, budget, &stopped)?;
            if shot.protected
                || shot.consent != request
                || !shot.valid.load(Ordering::Acquire)
                || stopped()
            {
                return Err(denied());
            }
            let Pixels {
                width: w,
                height: h,
                rgba,
            } = shot.pixels;
            if !budget.fits(w, h) || rgba.len() != 4 * w * h {
                return Err(limit());
            }
            turn.output_valid = Some(shot.valid);
            out.record(|o| {
                o.0.extend_from_slice(&data[..n]);
                o.record(|o| {
                    o.record(|o| {
                        o.i64(w as u64).i64(h as u64);
                    });
                    o.i64((4 * w) as u64).bytes(&rgba);
                });
            });
        } else {
            if !policy.print {
                return Err(denied());
            }
            let op = positive(&mut i)? as i64;
            let (tag, mut view) = case(&mut i)?;
            let page = match tag {
                0 => None,
                1 => {
                    let number = positive(&mut view)?;
                    let total = positive(&mut view)?;
                    if number > total || total > policy.budget.pages {
                        return Err(limit());
                    }
                    Some((number, total))
                }
                _ => return Err(bad()),
            };
            let mut raster = section(&mut view)?;
            let mut extent = section(&mut raster)?;
            let width = positive(&mut extent)?;
            let height = positive(&mut extent)?;
            let stride = positive(&mut raster)?;
            if !policy.budget.fits(width, height)
                || stride < width * 4
                || stride > policy.budget.bytes / height
                || raster.count() != Some(height * stride)
            {
                return Err(limit());
            }
            let rows = raster.take(height * stride).ok_or_else(bad)?;
            let mut rgba = Vec::with_capacity(width * height * 4);
            for row in rows.chunks_exact(stride) {
                rgba.extend_from_slice(&row[..width * 4])
            }
            if stopped() {
                return Err(closed());
            }
            self.claim((member, 0, op))?;
            policy
                .portal
                .print(
                    op,
                    page,
                    Pixels {
                        width,
                        height,
                        rgba,
                    },
                    &stopped,
                )
                .map_err(|_| io::Error::other(PlatformError("submission_unknown")))?;
        }
        Ok(out.0)
    }
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn media_output(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        self.perform_media(
            site,
            member,
            input,
            mem,
            Contract::MediaOutput,
            ["output.capture", "output.print_page"][member],
        )
        .await
    }
    pub(in crate::runtime::v5::allowed) async fn media(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        self.perform_media(
            site,
            member,
            input,
            mem,
            Contract::Media,
            [
                "media.decode",
                "media.encode",
                "media.pdf",
                "media.layout",
                "media.render",
            ][member],
        )
        .await
    }
    async fn perform_media(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
        contract: Contract,
        op: &'static str,
    ) -> Result<Reply, String> {
        let error = |e| Reply::Done(problem(op, e, None, None));
        if let What::MediaOutput(controls) = &site.what {
            if *controls.owner.get_or_init(|| self.vm.id) != self.vm.id {
                return Ok(error(denied()));
            }
        }
        let Some(mut turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        static SLOTS: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
        let Ok(slot) = SLOTS
            .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(2)))
            .clone()
            .try_acquire_owned()
        else {
            return Ok(error(io::ErrorKind::WouldBlock.into()));
        };
        let data = contract.abi().1.encode(input, mem)?;
        let stop = turn.stop.clone();
        let work = net::io().spawn_blocking(move || {
            let _slot = slot;
            let result = match &site.what {
                What::Media(m) => m.run(member, data, &turn.stop),
                What::MediaOutput(o) => o.execute(member, &data, &mut turn),
                _ => Err(denied()),
            };
            (turn, result)
        });
        let Some(done) = stop.until(work).await else {
            return Ok(Reply::Cancelled);
        };
        let (turn, result) = done.map_err(|e| e.to_string())?;
        if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(result.map(Reply::Done).unwrap_or_else(error))
    }
}
