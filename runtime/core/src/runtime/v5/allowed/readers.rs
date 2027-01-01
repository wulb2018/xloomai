//! 读取器在空闲和借出之间移动同一个文件。文件先于授权登记释放。
use super::*;
pub(super) mod objects;
use crate::runtime::resources::{Handle, Managed, Scope, Table};
use x_files::{RawCode, Reader, Retry, Source};

pub(super) static TABLE: Table<FileSlot> = Table::new(64);

pub(in crate::runtime) fn counts(instance: &Arc<Mutex<Inner>>) -> crate::runtime::ConnectionCounts {
    TABLE.counts(instance)
}

#[derive(Default, Clone)]
pub(in crate::runtime::v5) struct Readers(
    Arc<Scope<FileSlot>>,
    Arc<objects::endpoint::Tickets>,
    Arc<Mutex<objects::ipc::Book>>,
);

struct OpenFile {
    file: Device,
    _registration: Arc<Turn>,
}

impl Drop for OpenFile {
    fn drop(&mut self) {
        if let Device::Surface(slot) = &mut self.file {
            let session = slot.take();
            let registration = self._registration.clone();
            net::io().spawn_blocking(move || {
                drop(session);
                drop(registration);
            });
        }
    }
}
enum Device {
    Surface(Option<Box<objects::surface::Session>>),
    Camera(Box<crate::devices::Stream>),
    Port(Box<objects::ports::Connection>),
    Audio(Box<objects::voice::Channel>),
    Credential(Box<x_keys::vault::Reference>),
    Local(Box<objects::ipc::Local>),
    Network(Box<objects::endpoint::Transport>),
    Session(Box<crate::program::session::Session>),
    Watch(Box<x_files::objects::watch::Watch>),
    Reader(Reader),
    Object(Box<x_files::objects::Opened>),
}

pub(super) struct FileSlot {
    site: StrandId,
    gate: Arc<Gate>,
    idle: Mutex<Option<OpenFile>>,
}

impl Managed for FileSlot {
    type Kind = StrandId;
    fn kind(&self) -> StrandId {
        self.site
    }
    fn stop(&self) {
        let idle = self.idle.lock().unwrap().take();
        drop(idle);
    }
}

type FileHandle = Arc<Handle<FileSlot>>;

// 取消等待不会取走阻塞线程手中的文件。线程退出时再决定归还或释放。
struct Loan {
    handle: FileHandle,
    held: Option<OpenFile>,
}

impl Drop for Loan {
    fn drop(&mut self) {
        if let Some(Device::Network(n)) = self.held.as_ref().map(|h| &h.file) {
            n.release_unissued();
        }
        let mut idle = self.handle.value.idle.lock().unwrap();
        if !self.handle.closed() {
            *idle = self.held.take();
        }
    }
}

enum Pending {
    Notice(
        Turn,
        tokio::sync::OwnedSemaphorePermit,
        Arc<std::sync::atomic::AtomicBool>,
    ),
    Open(FileHandle),
    Borrow(Loan, Option<u64>),
}

pub(in crate::runtime::v5) struct Delivery(Option<Pending>);

impl Drop for Delivery {
    fn drop(&mut self) {
        if let Some(Pending::Open(handle)) = self.0.take() {
            handle.close();
        }
    }
}

impl Delivery {
    // 和关闭竞争时以最后一次检查为准。借出期间其他操作看不到未提交位置。
    pub(in crate::runtime::v5) fn accept(mut self, received: &mut bool) -> bool {
        let handle = match self.0.as_ref().unwrap() {
            Pending::Notice(turn, _permit, ack) => {
                if turn.stop.stopped() || !turn.accepts(false) {
                    return false;
                }
                ack.store(true, std::sync::atomic::Ordering::Release);
                *received = true;
                return true;
            }
            Pending::Open(h) => {
                match h.value.idle.lock().unwrap().as_ref().map(|v| &v.file) {
                    Some(Device::Port(port)) if !port.live() => return false,
                    Some(Device::Camera(stream)) if !stream.queue.live() => return false,
                    _ => (),
                }
                h
            }
            Pending::Borrow(loan, _) => &loan.handle,
        };
        if !handle.value.gate.open() || handle.closed() {
            return false;
        }
        if let Some(Pending::Borrow(mut loan, Some(next))) = self.0.take() {
            match &mut loan.held.as_mut().unwrap().file {
                Device::Reader(reader) => reader
                    .set_position(next)
                    .expect("the read result and the absolute position were checked"),
                Device::Object(file) => file.position = next,
                Device::Watch(w) => w.accept(next),
                Device::Session(s) => s.consume(next),
                Device::Local(x) => x.accept(next),
                Device::Network(n) => n.accept(next),
                Device::Surface(_) | Device::Credential(_) => return false,
                Device::Camera(stream) => {
                    if !stream.queue.accept(next) {
                        return false;
                    }
                }
                Device::Port(port) => {
                    if !port.accept(next) {
                        return false;
                    }
                }
                Device::Audio(audio) => {
                    if !audio.accept() {
                        return false;
                    }
                }
            }
            // pay 恰在交付后到期时，不能把已推进的位置报告成未消费。
            *received = true;
        }
        true
    }
}

fn failure(operation: &'static str, tag: u32, len: Option<u64>) -> Reply {
    let mut out = Output(vec![1]);
    system::SystemError {
        operation,
        source: Source::Library,
        raw: RawCode::Absent,
        bytes: len.map(|n| (Some(n), Some(0))),
        outcome_known: true,
        retry: if tag == 5 {
            Retry::WhenReady
        } else {
            Retry::No
        },
    }
    .write(&mut out, |o| system::choice(o, tag));
    Reply::Done(out.0)
}
impl Call<'_> {
    async fn open_file(&mut self, site: Arc<Site>, path: String) -> Result<Reply, String> {
        let What::Folder(folder, _) = &site.what else {
            return Err("a reader needs a folder".into());
        };
        let Some(seat) = site.gate.readers.reserve(self.vm.resource_owner()) else {
            return Ok(failure("fs.open_reader", 5, None));
        };
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let own = self.vm.st().own_places();
        let folder = folder.clone();
        let stop = turn.stop.clone();
        let work = net::io().spawn_blocking(move || {
            let own: Vec<_> = own.iter().filter_map(|p| files::real(p)).collect();
            let file = folder.open_reader(&path, &own)?;
            Ok(OpenFile {
                file: Device::Reader(file),
                _registration: Arc::new(turn.idle()),
            })
        });
        let Some(result) = stop.until(work).await else {
            return Ok(Reply::Cancelled);
        };
        let file = match result {
            Ok(Ok(file)) => file,
            Ok(Err(detail)) => return system::failure(detail),
            Err(_) => return Ok(failure("fs.open_reader", 18, None)),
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
        Ok(Reply::Done(out.0))
    }

    pub(super) async fn reader(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let codec = &Contract::Readers.abi().1;
        if member == 0
            && input
                .word(&mem, 0, 8)
                .ok_or("missing path length")?
                .saturating_add(4)
                > codec.byte_limit() as u64
        {
            return Ok(failure("fs.open_reader", 6, None));
        }
        let data = codec.encode(input, mem)?;
        let mut args = Input::new(&data);
        if member == 0 {
            return self
                .open_file(site, args.string().ok_or("missing path")?)
                .await;
        }
        let id = args.i64().ok_or("missing reader number")?;
        let mut number = || args.i64().ok_or("missing reader argument");
        let (op, start, len) = match member {
            1 => ("fs.reader.read", None, Some(number()?)),
            2 => ("fs.reader.read_at", Some(number()?), Some(number()?)),
            3 => ("fs.reader.position", None, None),
            4 => ("fs.reader.set_position", Some(number()?), None),
            5 => ("fs.reader.close", None, None),
            _ => return Err("invalid reader member".into()),
        };
        if start.is_some_and(|n| n < 0) || len.is_some_and(|n| n < 0) {
            return Ok(Reply::Broken(format!(
                "the position and length of {op} cannot be negative"
            )));
        }
        let start = start.map(|n| n as u64);
        let len = len.map(|n| n as u64);
        let found = site
            .gate
            .readers
            .find(self.vm.resource_owner(), site.id, id)
            .filter(|h| h.belongs(&self.readers.0));
        if member == 5 {
            if let Some(handle) = found {
                handle.close()
            }
            return Ok(Reply::Done(vec![]));
        }
        let Some(handle) = found else {
            return Ok(failure(op, 14, len));
        };
        let held = handle.value.idle.lock().unwrap().take();
        let Some(file) = held else {
            return Ok(failure(op, if handle.closed() { 14 } else { 5 }, len));
        };
        let Device::Reader(ref reader) = file.file else {
            unreachable!()
        };
        let pos = reader.position();
        let mut loan = Loan {
            handle,
            held: Some(file),
        };
        let mut out = Output(vec![0]);
        let mut next = None;
        if let Some(n) = len {
            let Some(turn) = self.turn(&site).await else {
                return Ok(Reply::Cancelled);
            };
            let stop = turn.stop.clone();
            let work = net::io().spawn_blocking(move || {
                let _turn = turn;
                let Device::Reader(reader) = &mut loan.held.as_mut().unwrap().file else {
                    unreachable!()
                };
                let chunk = reader.read_at(start.unwrap_or(pos), n);
                (loan, chunk)
            });
            let Some(result) = stop.until(work).await else {
                return Ok(Reply::Cancelled);
            };
            let Ok((returned, chunk)) = result else {
                return Ok(failure(op, 18, len));
            };
            loan = returned;
            let chunk = match chunk {
                Ok(c) => c,
                Err(mut detail) => {
                    detail.operation = op;
                    return system::failure(detail);
                }
            };
            if start.is_none() {
                next = Some(pos + chunk.bytes.len() as u64)
            }
            out.record(|o| {
                o.bytes(&chunk.bytes);
                o.0.push(chunk.detail.eof_observed.into())
            });
        } else if member == 3 {
            out.i64(pos);
        } else {
            next = start
        }
        self.delivery = Some(Delivery(Some(Pending::Borrow(loan, next))));
        Ok(Reply::Done(out.0))
    }
}
