use super::*;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path};

fn number(s: &str) -> io::Result<u64> {
    s.trim().parse().map_err(|_| invalid())
}

fn directory(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(path)
}

/// Expose only the original mode bits, never the directory name or contents.
pub struct XdgMode(File, u32, i64, i64);
impl XdgMode {
    pub fn open(path: &Path) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(invalid());
        }
        let file = directory(path)?;
        let m = file.metadata()?;
        Ok(Self(file, m.mode() & 0o777, m.ctime(), m.ctime_nsec()))
    }
}
impl Backend for XdgMode {
    fn source(&self) -> Source {
        Source::Xdg
    }
    fn state(&self) -> io::Result<(i64, Value)> {
        let m = self.0.metadata()?;
        if m.nlink() == 0
            || m.ctime() != self.2
            || m.ctime_nsec() != self.3
            || m.mode() & 0o777 != self.1
        {
            return Err(denied());
        }
        Ok((1, Value::Attribute(self.1.into())))
    }
}

/// Resident bytes of this process only. No command line or environment.
pub struct ProcResident;
impl Backend for ProcResident {
    fn source(&self) -> Source {
        Source::Proc
    }
    fn metrics(&self) -> io::Result<Metrics> {
        let stat = std::fs::read_to_string("/proc/self/statm")?;
        let pages = number(stat.split_whitespace().nth(1).ok_or_else(invalid)?)?;
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if size <= 0 {
            return Err(unsupported());
        }
        Ok(Metrics {
            memory: Some(pages.checked_mul(size as u64).ok_or_else(invalid)?),
            processes: Some(1),
            status: Status::Running,
            ..Default::default()
        })
    }
}

fn online() -> io::Result<Limit> {
    let list = std::fs::read_to_string("/sys/devices/system/cpu/online")?;
    cpu_list(&list)
}
fn cpu_list(list: &str) -> io::Result<Limit> {
    let mut count = 0u64;
    let mut previous = None;
    for entry in list.trim().split(',') {
        let (a, b) = entry.split_once('-').unwrap_or((entry, entry));
        let (a, b) = (number(a)?, number(b)?);
        if b < a || previous.is_some_and(|last| a <= last) {
            return Err(invalid());
        }
        count = count
            .checked_add(b - a)
            .and_then(|v| v.checked_add(1))
            .ok_or_else(invalid)?;
        previous = Some(b);
    }
    Ok(Limit::Finite(count.checked_mul(1000).ok_or_else(invalid)?))
}

/// Physical online capacity only, not an entitlement for a process.
pub struct OnlineCpu;
impl Backend for OnlineCpu {
    fn source(&self) -> Source {
        Source::Sysfs
    }
    fn metrics(&self) -> io::Result<Metrics> {
        Ok(Metrics {
            cpu: online()?,
            ..Default::default()
        })
    }
}

fn group_path() -> io::Result<PathBuf> {
    let rows = std::fs::read_to_string("/proc/self/cgroup")?;
    let rel = rows
        .lines()
        .find_map(|l| l.strip_prefix("0::/"))
        .ok_or_else(unsupported)?;
    if !Path::new(rel)
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(denied());
    }
    Ok(Path::new("/sys/fs/cgroup").join(rel))
}
fn read_field(dir: &File, name: &str) -> io::Result<String> {
    let mut s = String::new();
    File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(format!("/proc/self/fd/{}/{name}", dir.as_raw_fd()))?
        .take(4097)
        .read_to_string(&mut s)?;
    if s.len() > 4096 {
        return Err(invalid());
    }
    Ok(s)
}
fn upper(dir: &File, name: &str) -> io::Result<Limit> {
    let text = match read_field(dir, name) {
        Ok(s) => s,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Limit::Unknown),
        Err(e) => return Err(e),
    };
    let mut parts = text.split_whitespace();
    let quota = parts.next().ok_or_else(invalid)?;
    let period = if name == "cpu.max" {
        number(parts.next().ok_or_else(invalid)?)?
    } else {
        1
    };
    if period == 0 || parts.next().is_some() {
        return Err(invalid());
    }
    if quota == "max" {
        return Ok(Limit::Unlimited);
    }
    let n = number(quota)?;
    if name != "cpu.max" {
        return Ok(Limit::Finite(n));
    }
    let milli = u128::from(n) * 1000 / u128::from(period);
    if n > 0 && milli == 0 {
        return Ok(Limit::Unknown);
    }
    Ok(Limit::Finite(milli.try_into().map_err(|_| invalid())?))
}

/// Additional ceilings supplied by the trusted embedder (including any
/// ancestors hidden by a namespace). Unknown ceilings stay unknown.
#[derive(Default, Clone, Copy)]
pub struct Ceilings {
    pub memory: Limit,
    pub cpu: Limit,
    pub tasks: Limit,
}
pub struct OwnCgroup {
    path: PathBuf,
    dirs: Vec<File>,
    outer: Ceilings,
}
impl OwnCgroup {
    pub fn open(outer: Ceilings) -> io::Result<Self> {
        let path = group_path()?;
        let root = Path::new("/sys/fs/cgroup");
        if path == root {
            return Err(unsupported());
        }
        let dirs = path
            .ancestors()
            .take_while(|p| *p != root)
            .map(directory)
            .collect::<io::Result<Vec<_>>>()?;
        let group = Self { path, dirs, outer };
        group.verify()?;
        Ok(group)
    }
    fn verify(&self) -> io::Result<()> {
        if group_path()? != self.path {
            return Err(denied());
        }
        for (d, p) in self.dirs.iter().zip(self.path.ancestors()) {
            let a = d.metadata()?;
            let b = std::fs::symlink_metadata(p)?;
            if !b.is_dir() || a.dev() != b.dev() || a.ino() != b.ino() {
                return Err(denied());
            }
        }
        Ok(())
    }
}
impl Backend for OwnCgroup {
    fn source(&self) -> Source {
        Source::Cgroup
    }
    fn metrics(&self) -> io::Result<Metrics> {
        self.verify()?;
        let mut caps = self.outer;
        caps.cpu = caps.cpu.intersect(online()?);
        let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        let physical = if pages > 0 && size > 0 {
            Limit::Finite(
                (pages as u64)
                    .checked_mul(size as u64)
                    .ok_or_else(invalid)?,
            )
        } else {
            Limit::Unknown
        };
        caps.memory = caps.memory.intersect(physical);
        for d in &self.dirs {
            match read_field(d, "cpuset.cpus.effective") {
                Ok(s) => caps.cpu = caps.cpu.intersect(cpu_list(&s)?),
                Err(e) if e.kind() == ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
            caps.memory = caps.memory.intersect(upper(d, "memory.max")?);
            caps.cpu = caps.cpu.intersect(upper(d, "cpu.max")?);
            caps.tasks = caps.tasks.intersect(upper(d, "pids.max")?);
        }
        let current = |name| match read_field(&self.dirs[0], name) {
            Ok(s) => number(&s).map(Some),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        };
        let result = Metrics {
            memory: current("memory.current")?,
            memory_limit: caps.memory,
            cpu: caps.cpu,
            processes: current("pids.current")?,
            process_limit: caps.tasks,
            ..Default::default()
        };
        self.verify()?;
        Ok(result)
    }
}

struct Journal;
impl Backend for Journal {
    fn source(&self) -> Source {
        Source::Journal
    }
    fn metrics(&self) -> io::Result<Metrics> {
        Ok(Metrics::default())
    }
}

/// Host-initiated snapshot of systemd unit-start markers. The executable,
/// filter and projection are fixed. No journal text reaches the view.
pub fn startup_events(object: i64, account: i64) -> io::Result<Arc<View>> {
    const MARKER: &str = "39f53479d3a045ac8e11786248231fbf";
    let view = View::new(object, account, Arc::new(Journal))?;
    if !Path::new("/run/systemd/system").is_dir() {
        return Err(unsupported());
    }
    let output = std::process::Command::new("/usr/bin/timeout")
        .env_clear()
        .current_dir("/")
        .args([
            "--kill-after=1s",
            "3s",
            "/usr/bin/journalctl",
            "--no-pager",
            "--system",
            "--output=cat",
            "--output-fields=MESSAGE_ID",
            "--lines=128",
            "_PID=1",
            &format!("MESSAGE_ID={MARKER}"),
        ])
        .output()?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Err(unsupported());
    }
    let records = std::str::from_utf8(&output.stdout).map_err(|_| invalid())?;
    if records.lines().count() > 128 {
        return Err(invalid());
    }
    for line in records.lines() {
        if line != MARKER {
            return Err(invalid());
        }
        view.publish(id()?, None, Activity::Startup, None)?;
    }
    Ok(view)
}
