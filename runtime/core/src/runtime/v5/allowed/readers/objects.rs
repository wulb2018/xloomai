pub(in crate::runtime::v5::allowed) mod admin;
mod camera;
mod channel;
mod compute;
pub(in crate::runtime::v5::allowed) mod devices;
pub(in crate::runtime::v5::allowed) mod endpoint;
pub(in crate::runtime::v5::allowed) mod gui;
pub(in crate::runtime::v5::allowed) mod ipc;
pub(in crate::runtime::v5::allowed) mod jobs;
pub(in crate::runtime::v5::allowed) mod launcher;
pub(in crate::runtime::v5::allowed) mod media;
pub(in crate::runtime::v5::allowed) mod ports;
mod printer;
mod sessions;
pub(in crate::runtime::v5::allowed::readers) mod surface;
pub(in crate::runtime::v5::allowed) mod vault;
pub(in crate::runtime::v5::allowed) mod voice;
use super::*;
use std::{
    ffi::{OsStr, OsString},
    io,
};
use x_files::objects::{Access, Creation, Evidence, Info, Names, Opened, Options, Root, Target};
type ResultIo<T> = io::Result<T>;

impl Runtime {
    pub fn allow_changes(
        &self,
        strand: &str,
        key: &str,
        root: Root,
        wait: Duration,
    ) -> Result<(), String> {
        self.allow_objects(strand, key, root, Kind::Changes, wait, None)
    }
    pub fn allow_files(
        &self,
        strand: &str,
        key: &str,
        root: Root,
        wait: Duration,
    ) -> Result<(), String> {
        self.allow_objects(strand, key, root, Kind::Files, wait, None)
    }
    pub fn allow_directory(
        &self,
        strand: &str,
        key: &str,
        root: Root,
        wait: Duration,
    ) -> Result<(), String> {
        self.allow_objects(strand, key, root, Kind::Directory, wait, None)
    }
    pub(crate) fn allow_listing_once(
        &self,
        strand: &str,
        key: &str,
        root: Root,
        wait: Duration,
    ) -> Result<(), String> {
        self.allow_objects(
            strand,
            key,
            root,
            Kind::Directory,
            wait,
            Some(Arc::default()),
        )
    }
    fn allow_objects(
        &self,
        strand: &str,
        key: &str,
        root: Root,
        kind: Kind,
        wait: Duration,
        listing: Option<Arc<OnceLock<()>>>,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant file objects".into());
        }
        self.install_allowed(
            strand,
            key,
            What::Objects(kind, Arc::new(root), OnceLock::new(), listing),
            false,
            wait,
        )
    }
}
const FILES: [&str; 13] = [
    "files.open",
    "files.metadata",
    "files.read",
    "files.read_at",
    "files.seek",
    "files.write",
    "files.write_at",
    "files.resize",
    "files.sync",
    "files.try_lock",
    "files.unlock",
    "files.publish",
    "files.close",
];
const DIRECTORY: [&str; 13] = [
    "directory.entries",
    "directory.metadata",
    "directory.link_target",
    "directory.make",
    "directory.copy_file",
    "directory.rename",
    "directory.hard_link",
    "directory.symbolic_link",
    "directory.permissions",
    "directory.set_permissions",
    "directory.recycle",
    "directory.delete_permanently",
    "directory.sync",
];
fn bad() -> io::Error {
    io::ErrorKind::InvalidInput.into()
}
fn byte(input: &mut Input<'_>) -> ResultIo<u8> {
    Ok(input.take(1).ok_or_else(bad)?[0])
}
fn section<'a>(input: &mut Input<'a>) -> ResultIo<Input<'a>> {
    let n = input.count().ok_or_else(bad)?;
    Ok(Input::new(input.take(n).ok_or_else(bad)?))
}
fn case<'a>(input: &mut Input<'a>) -> ResultIo<(usize, Input<'a>)> {
    Ok((input.count().ok_or_else(bad)?, section(input)?))
}
fn path(input: &mut Input<'_>) -> ResultIo<Names> {
    let mut p = section(input)?;
    let n = p.count().ok_or_else(bad)?;
    if n > 256 {
        return Err(bad());
    }
    let mut names = Names::new();
    for _ in 0..n {
        names.push(native(&mut p)?);
    }
    Ok(names)
}
fn native(p: &mut Input<'_>) -> ResultIo<OsString> {
    let (kind, mut data) = case(p)?;
    if kind != usize::from(cfg!(windows)) {
        return Err(bad());
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Ok(OsString::from_vec(data.bytes().ok_or_else(bad)?))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        let count = data.count().ok_or_else(bad)?;
        let units = data
            .take(count * 2)
            .ok_or_else(bad)?
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect::<Vec<_>>();
        Ok(OsString::from_wide(&units))
    }
}
fn options(data: &[u8]) -> ResultIo<Options> {
    let mut input = section(&mut Input::new(data))?;
    let (tag, mut fields) = case(&mut input)?;
    let target = match tag {
        0 => Target::Single,
        1 => Target::Child(path(&mut fields)?),
        2 => Target::Temporary(path(&mut fields)?),
        _ => return Err(bad()),
    };
    let access = match case(&mut input)?.0 {
        0 => Access::Read,
        1 => Access::Update,
        2 => Access::Append,
        _ => return Err(bad()),
    };
    let creation = match case(&mut input)?.0 {
        0 => Creation::Existing,
        1 => Creation::Exclusive,
        2 => Creation::OpenOrCreate,
        3 => Creation::Truncate,
        _ => return Err(bad()),
    };
    Ok(Options {
        target,
        access,
        creation,
        sparse: byte(&mut input)? != 0,
    })
}
fn name(out: &mut Output, s: &OsStr) {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        out.u32(0).record(|o| {
            o.bytes(s.as_bytes());
        });
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        out.u32(1).record(|o| {
            let units = s.encode_wide().collect::<Vec<_>>();
            o.u32(units.len() as u32);
            for u in units {
                o.0.extend(u.to_le_bytes())
            }
        });
    }
}
fn timestamp(t: std::time::SystemTime) -> Option<i64> {
    let ns = match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    };
    ns.try_into().ok()
}
fn metadata(out: &mut Output, info: &Info) {
    let m = &info.metadata;
    #[cfg(unix)]
    let (mode, links, sparse, reparse) = {
        use std::os::unix::fs::MetadataExt;
        (Some(m.mode() & 0o777), Some(m.nlink()), None::<bool>, false)
    };
    #[cfg(windows)]
    let (mode, links, sparse, reparse) = {
        use std::os::windows::fs::MetadataExt;
        (
            None::<u32>,
            None::<u64>,
            Some(m.file_attributes() & 0x200 != 0),
            m.file_attributes() & 0x400 != 0,
        )
    };
    out.record(|o| {
        system::choice(
            o,
            if m.is_symlink() {
                2
            } else if reparse {
                3
            } else if m.is_dir() {
                1
            } else if m.is_file() {
                0
            } else {
                4
            },
        );
        o.option(&info.identity, |o, (volume, id)| {
            o.record(|r| {
                r.bytes(&volume.to_le_bytes()).bytes(id);
            })
        });
        o.option(
            &m.is_file()
                .then_some(m.len())
                .filter(|v| *v <= i64::MAX as u64),
            |o, &v| {
                o.i64(v);
            },
        );
        for time in [m.modified(), m.created()] {
            o.option(&time.ok().and_then(timestamp), |o, &v| {
                o.record(|i| {
                    i.i64(v as u64);
                })
            });
        }
        o.option(&mode, |o, &v| {
            o.u32(v);
        });
        o.option(&links, |o, &v| {
            o.i64(v);
        });
        o.option(&sparse, |o, &v| o.0.push(v as u8));
    });
}
fn evidence(out: &mut Output, e: &Evidence) {
    out.record(|o| {
        o.option(&e.visible, |o, &v| o.0.push(v.into()));
        o.0.extend([e.file_synced as u8, e.directory_synced as u8]);
        o.option(&e.backup, |o, &v| o.0.push(v.into()));
    });
}
fn problem(
    op: &'static str,
    e: io::Error,
    amount: Option<u64>,
    publication: Option<&Evidence>,
) -> Vec<u8> {
    let mut out = Output(vec![1]);
    let code = e.raw_os_error();
    let source = if code.is_some() {
        Source::System
    } else if e.kind() == io::ErrorKind::PermissionDenied {
        Source::Policy
    } else {
        Source::Library
    };
    let uncertain_write = op == "ports.write"
        || (cfg!(windows) && op == "sessions.write" && code.is_some())
        || (op == "ipc.links.send" && e.kind() != io::ErrorKind::InvalidInput)
        || (op == "ipc.views.write" && (code.is_some() || e.kind() == io::ErrorKind::WriteZero));
    let write = |o: &mut Output| {
        system::SystemError {
            operation: op,
            source,
            raw: code.map_or(RawCode::Absent, |c| RawCode::Value {
                domain: if cfg!(windows) {
                    x_files::Domain::Win32
                } else {
                    x_files::Domain::Errno
                },
                code: c as u32,
            }),
            bytes: amount.map(|n| (Some(n), (!uncertain_write).then_some(0))),
            outcome_known: !(uncertain_write
                || op == "admin.commit"
                || matches!(op, "directory.copy_file" | "directory.recycle")
                || e.get_ref()
                    .and_then(|v| v.downcast_ref::<gui::PlatformError>())
                    .is_some_and(|v| matches!(v.0, "submission_unknown" | "inspect_installation"))),
            retry: Retry::No,
        }
        .write(o, |o| {
            if let Some(reason) = e
                .get_ref()
                .and_then(|e| e.downcast_ref::<gui::PlatformError>())
            {
                return system::other(o, reason.0);
            }
            match e.kind() {
                io::ErrorKind::InvalidInput
                    if op == "audio.play" || op == "audio.capture" || op == "speech.recognize" =>
                {
                    system::choice(o, 7)
                }
                io::ErrorKind::InvalidInput if op == "audio.open" || op.starts_with("input.") => {
                    system::choice(o, 10)
                }
                io::ErrorKind::InvalidInput if op.starts_with("web.") => system::choice(o, 10),
                io::ErrorKind::InvalidInput
                    if op.starts_with("gui.")
                        || op.starts_with("media.")
                        || op.starts_with("output.") =>
                {
                    system::choice(o, 10)
                }
                io::ErrorKind::InvalidData if op == "jobs.next" => system::other(o, "history_gap"),
                io::ErrorKind::InvalidData if op.starts_with("jobs.") => {
                    system::other(o, "unverified_history")
                }
                io::ErrorKind::Unsupported => system::other(o, "unsupported"),
                io::ErrorKind::InvalidInput
                    if amount.is_some()
                        || op.starts_with("admin.")
                        || op.starts_with("camera.")
                        || op.starts_with("printer.")
                        || op.starts_with("compute.")
                        || op.starts_with("surface.")
                        || op.starts_with("ports.")
                        || op.starts_with("devices.")
                        || op.starts_with("ipc.")
                        || op.starts_with("jobs.") =>
                {
                    system::choice(o, 7)
                }
                io::ErrorKind::InvalidInput => system::choice(o, 2),
                io::ErrorKind::NotConnected => system::choice(o, 14),
                _ => system::kind(o, x_files::Reason::Io(e.kind())),
            }
        });
    };
    if let Some(e) = publication {
        out.record(|o| {
            write(o);
            evidence(o, e)
        })
    } else {
        write(&mut out)
    }
    out.0
}
fn number(input: &mut Input<'_>) -> ResultIo<u64> {
    input.i64().and_then(|v| v.try_into().ok()).ok_or_else(bad)
}
fn operation(root: &Root, f: &mut Opened, index: usize, data: &[u8]) -> (Vec<u8>, Option<u64>) {
    let mut input = Input::new(data);
    let mut out = Output(vec![0]);
    let mut next = None;
    let mut amount = None;
    let mut publication = Evidence {
        visible: Some(false),
        backup: Some(false),
        ..Default::default()
    };
    let result = (|| -> ResultIo<()> {
        match index {
            1 => metadata(
                &mut out,
                &Info {
                    metadata: f.metadata()?,
                    identity: f.identity().ok(),
                },
            ),
            2 | 3 => {
                let at = if index == 2 {
                    f.position
                } else {
                    number(&mut input)?
                };
                let n = number(&mut input)?;
                amount = Some(n);
                let bytes = f.read_at(at, n as usize)?;
                if index == 2 {
                    next = Some(at + bytes.len() as u64)
                }
                out.record(|o| {
                    o.bytes(&bytes);
                    o.0.push((bytes.is_empty() && n != 0) as u8);
                });
            }
            4 => {
                let (base, mut arg) = case(&mut input)?;
                let pos = f.seek(base as u32, arg.i64().ok_or_else(bad)?)?;
                out.i64(pos);
                next = Some(pos);
            }
            5 | 6 => {
                let at = if index == 5 {
                    None
                } else {
                    Some(number(&mut input)?)
                };
                let bytes = input.bytes().ok_or_else(bad)?;
                amount = Some(bytes.len() as u64);
                out.i64(f.write(at, &bytes)? as u64);
            }
            7 => f.resize(number(&mut input)?)?,
            8 => f.sync(case(&mut input)?.0 == 1)?,
            9 => f.lock(case(&mut input)?.0 == 1)?,
            10 => f.unlock()?,
            11 => {
                let mut request = section(&mut input)?;
                let dest = path(&mut request)?;
                let backup = if byte(&mut request)? == 0 {
                    None
                } else {
                    Some(path(&mut request)?)
                };
                f.publish(
                    root,
                    &dest,
                    backup.as_deref(),
                    byte(&mut request)? != 0,
                    &mut publication,
                )?;
                evidence(&mut out, &publication)
            }
            _ => return Err(bad()),
        }
        Ok(())
    })();
    match result {
        Ok(()) => (out.0, next),
        Err(e) => (
            problem(
                FILES[index],
                e,
                amount,
                (index == 11).then_some(&publication),
            ),
            None,
        ),
    }
}

fn directory(
    root: &Root,
    index: usize,
    data: &[u8],
    listing: Option<&OnceLock<()>>,
) -> ResultIo<Vec<u8>> {
    let mut input = Input::new(data);
    let p = path(&mut input)?;
    // A remembered listing is narrower than an ordinary read-only directory.
    // Claim before I/O so concurrent or failed attempts cannot read twice.
    if let Some(used) = listing {
        if index != 0 || !p.is_empty() || used.set(()).is_err() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    let mut out = Output(vec![0]);
    match index {
        0 => {
            let rows = root.entries(&p)?;
            out.list(&rows, |o, (s, m)| {
                name(o, s);
                metadata(o, m)
            });
        }
        1 => metadata(&mut out, &root.info(&p)?),
        2 => name(&mut out, &root.link_target(&p)?),
        3 => root.make(&p)?,
        4 => root.copy_file(&p, &path(&mut input)?)?,
        5 => root.rename(&p, &path(&mut input)?)?,
        6 | 7 => root.link(&p, &path(&mut input)?, index == 7)?,
        8 => {
            let data = root.permissions(&p)?;
            out.u32(cfg!(windows) as u32).record(|o| {
                if cfg!(windows) {
                    o.bytes(&data);
                } else {
                    o.0.extend(data)
                }
            });
        }
        9 => {
            let (tag, mut arg) = case(&mut input)?;
            if tag != usize::from(cfg!(windows)) {
                return Err(io::ErrorKind::Unsupported.into());
            }
            if cfg!(windows) {
                root.set_permissions(&p, &arg.bytes().ok_or_else(bad)?)?
            } else {
                root.set_permissions(&p, arg.take(4).ok_or_else(bad)?)?
            }
        }
        10 | 11 => root.remove(&p, index == 10)?,
        12 => root.sync(&p)?,
        _ => return Err(bad()),
    }
    if out.0.len() > Contract::Directory.abi().1.byte_limit() {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(out.0)
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn objects(
        &mut self,
        site: Arc<Site>,
        contract: Contract,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let (root, listing) = match &site.what {
            What::Objects(_, root, owner, listing) => {
                if *owner.get_or_init(|| self.vm.id) != self.vm.id {
                    return Err("the object interface has to be granted again".into());
                }
                (root.clone(), listing.clone())
            }
            What::Folder(_, Some(root)) => (root.clone(), None),
            _ => return Err("invalid object grant".into()),
        };
        // 人放行的文件夹里可能有宿主自己的数据，和 std.fs.Folder 一样不给。
        let own = match &site.what {
            What::Folder(..) => self.vm.st().own_places(),
            _ => vec![],
        };
        let protect = move |root: &Root| {
            let own: Vec<_> = own.iter().filter_map(|p| files::real(p)).collect();
            root.protect(&own)
        };
        let data = contract.abi().1.encode(input, mem)?;
        if contract == Contract::Directory {
            let Some(turn) = self.turn(&site).await else {
                return Ok(Reply::Cancelled);
            };
            let work = net::io().spawn_blocking(move || {
                let reply = if turn.stop.stopped() {
                    vec![]
                } else {
                    protect(&root);
                    directory(&root, member, &data, listing.as_deref())
                        .unwrap_or_else(|e| problem(DIRECTORY[member], e, None, None))
                };
                (turn, reply)
            });
            let (turn, reply) = work.await.map_err(|e| e.to_string())?;
            if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
                return Ok(Reply::Cancelled);
            }
            self.native_delivery = Some(turn);
            return Ok(Reply::Done(reply));
        }
        let changes = contract == Contract::Changes;
        let op = if changes {
            CHANGES[member]
        } else {
            FILES[member]
        };
        if member == 0 {
            let Some(seat) = site.gate.readers.reserve(self.vm.resource_owner()) else {
                return Ok(failure(op, 5, None));
            };
            let Some(turn) = self.turn(&site).await else {
                return Ok(Reply::Cancelled);
            };
            let work = net::io().spawn_blocking(move || {
                if turn.stop.stopped() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                protect(&root);
                let file = if changes {
                    let mut input = Input::new(&data);
                    let names = path(&mut input)?;
                    let capacity = number(&mut input)?;
                    Device::Watch(Box::new(root.watch(names, capacity as usize)?))
                } else {
                    Device::Object(Box::new(root.open(options(&data)?)?))
                };
                Ok::<_, io::Error>(OpenFile {
                    file,
                    _registration: Arc::new(turn.idle()),
                })
            });
            let file = match work.await.map_err(|e| e.to_string())? {
                Ok(file) => file,
                Err(e) => return Ok(Reply::Done(problem(op, e, None, None))),
            };
            let slot = FileSlot {
                site: site.id,
                gate: site.gate.clone(),
                idle: Mutex::new(Some(file)),
            };
            let Some(handle) = seat.publish(&self.readers.0, slot, || {
                site.gate.open() && !self.stop.stopped()
            }) else {
                return Ok(Reply::Cancelled);
            };
            let mut out = Output(vec![0]);
            out.i64(handle.id() as u64);
            self.delivery = Some(Delivery(Some(Pending::Open(handle))));
            return Ok(Reply::Done(out.0));
        }
        let id = Input::new(&data).i64().ok_or("missing file number")?;
        let found = site
            .gate
            .readers
            .find(self.vm.resource_owner(), site.id, id)
            .filter(|h| h.belongs(&self.readers.0));
        if member == (if changes { 4 } else { 12 }) {
            if let Some(h) = found {
                h.close()
            }
            return Ok(Reply::Done(vec![]));
        }
        let rejected = |kind: io::ErrorKind| {
            Reply::Done(problem(
                op,
                kind.into(),
                None,
                (member == 11).then_some(&Evidence {
                    visible: Some(false),
                    backup: Some(false),
                    ..Default::default()
                }),
            ))
        };
        let Some(handle) = found else {
            return Ok(rejected(io::ErrorKind::NotConnected));
        };
        let Some(held) = handle.value.idle.lock().unwrap().take() else {
            return Ok(rejected(io::ErrorKind::ResourceBusy));
        };
        let mut loan = Loan {
            handle,
            held: Some(held),
        };
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let work = net::io().spawn_blocking(move || {
            if turn.stop.stopped() || loan.handle.closed() {
                return None;
            }
            protect(&root);
            let (reply, next) = match &mut loan.held.as_mut().unwrap().file {
                Device::Object(file) => operation(&root, file, member, &data[8..]),
                Device::Watch(w) => observe(&root, w, member, &data[8..], || {
                    turn.stop.stopped() || loan.handle.closed()
                })
                .unwrap_or_else(|e| (problem(op, e, None, None), None)),
                Device::Surface(_)
                | Device::Camera(_)
                | Device::Port(_)
                | Device::Audio(_)
                | Device::Credential(_)
                | Device::Local(_)
                | Device::Network(_)
                | Device::Reader(_)
                | Device::Session(_) => {
                    unreachable!()
                }
            };
            Some((turn, loan, reply, next))
        });
        let Some((turn, loan, reply, next)) = work.await.map_err(|e| e.to_string())? else {
            return Ok(Reply::Cancelled);
        };
        if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
            return Ok(Reply::Cancelled);
        }
        self.delivery = Some(Delivery(Some(Pending::Borrow(loan, next))));
        Ok(Reply::Done(reply))
    }
}
const CHANGES: [&str; 5] = [
    "changes.open",
    "changes.now_ms",
    "changes.snapshot",
    "changes.next",
    "changes.close",
];
fn observe(
    root: &Root,
    watch: &mut x_files::objects::watch::Watch,
    index: usize,
    data: &[u8],
    stop: impl Fn() -> bool,
) -> ResultIo<(Vec<u8>, Option<u64>)> {
    use x_files::objects::watch::Hint;
    let mut out = Output(vec![0]);
    let mut commit = None;
    match index {
        1 => {
            out.i64(watch.now());
        }
        2 => {
            let snapshot = watch.snapshot(root)?;
            out.record(|o| {
                o.record(|i| {
                    i.bytes(&snapshot.identity.0.to_le_bytes())
                        .bytes(&snapshot.identity.1);
                });
                o.bytes(&snapshot.epoch).i64(snapshot.sequence);
                o.0.extend([cfg!(windows) as u8, snapshot.complete as u8]);
                o.list(&snapshot.entries, |o, (s, m)| {
                    name(o, s);
                    metadata(o, m)
                });
            });
            if out.0.len() > Contract::Changes.abi().1.byte_limit() {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            if snapshot.complete {
                commit = Some(0)
            }
        }
        3 => {
            let ms = number(&mut Input::new(data))?;
            match watch.next(root, ms, stop)? {
                Hint::Changed(n, t) => {
                    out.u32(0).record(|o| {
                        o.i64(n).i64(t);
                    });
                    commit = Some(n)
                }
                Hint::Overflow => system::choice(&mut out, 1),
                Hint::Invalidated => system::choice(&mut out, 2),
                Hint::Cancelled => system::choice(&mut out, 3),
                Hint::Timeout => system::choice(&mut out, 4),
            }
        }
        _ => return Err(bad()),
    }
    Ok((out.0, commit))
}
