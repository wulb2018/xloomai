use super::*;
use crate::program::{
    session::{Action, Chunk, Grant, Request, Session, Size},
    Cause, Detail, Program, Reason, Stage,
};
const OPS: [&str; 10] = [
    "sessions.open",
    "sessions.info",
    "sessions.write",
    "sessions.close_input",
    "sessions.read",
    "sessions.resize",
    "sessions.send_signal",
    "sessions.stop",
    "sessions.join",
    "sessions.close",
];
impl Runtime {
    pub fn allow_sessions(
        &self,
        strand: &str,
        key: &str,
        program: &std::path::Path,
        keys: Vec<OsString>,
        signals: bool,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant program sessions".into());
        }
        let grant = Grant {
            program: Program::open(program)?,
            keys,
            signals,
        };
        self.install_allowed(
            strand,
            key,
            What::Sessions(Arc::new(grant), OnceLock::new()),
            false,
            wait,
        )
    }
}
fn size(input: &mut Input<'_>) -> ResultIo<Size> {
    let mut fields = section(input)?;
    let mut unit = || {
        number(&mut fields).and_then(|v| {
            if (1..=32767).contains(&v) {
                Ok(v as u16)
            } else {
                Err(bad())
            }
        })
    };
    Ok((unit()?, unit()?))
}
pub(super) fn request(data: &[u8]) -> ResultIo<Request> {
    let mut input = section(&mut Input::new(data))?;
    let n = input.count().ok_or_else(bad)?;
    if n > 4096 {
        return Err(bad());
    }
    let args = (0..n)
        .map(|_| native(&mut input))
        .collect::<ResultIo<_>>()?;
    let n = input.count().ok_or_else(bad)?;
    if n > 256 {
        return Err(bad());
    }
    let mut env = Vec::new();
    for _ in 0..n {
        let mut fields = section(&mut input)?;
        let k = native(&mut fields)?;
        let v = if byte(&mut fields)? == 0 {
            None
        } else {
            Some(native(&mut fields)?)
        };
        env.push((k, v))
    }
    let directory = input.option().ok_or_else(bad)?;
    let (transport, mut arg) = case(&mut input)?;
    let terminal = match transport {
        0 => None,
        1 => Some(size(&mut arg)?),
        _ => return Err(bad()),
    };
    Ok(Request {
        args,
        env,
        directory,
        terminal,
        mode: case(&mut input)?.0 as u32,
        limit: Duration::from_nanos(number(&mut input)?),
        capacity: number(&mut input)? as usize,
    })
}
fn answer(
    s: &mut Session,
    member: usize,
    data: &[u8],
    stop: impl Fn() -> bool,
) -> ResultIo<(Vec<u8>, Option<u64>)> {
    let mut input = Input::new(data);
    let mut out = Output(vec![0]);
    let mut consume = None;
    match member {
        1 => out.record(|o| {
            o.i64(s.pid.into());
            system::choice(o, s.mode);
            if let Some((cols, rows)) = s.terminal {
                o.u32(1).record(|o| {
                    o.record(|v| {
                        v.i64(cols.into()).i64(rows.into());
                    })
                })
            } else {
                system::choice(o, 0)
            }
        }),
        2 => {
            let b = input.bytes().ok_or_else(bad)?;
            out.i64(s.write(&b)? as u64);
        }
        3 => s.close_input()?,
        4 => {
            let channel = case(&mut input)?.0;
            let n = number(&mut input)? as usize;
            match s.read(channel, n, number(&mut input)?, stop)? {
                Chunk::Data(bytes) => {
                    consume = Some(((channel % 2) as u64) << 32 | bytes.len() as u64);
                    out.u32(0).record(|o| {
                        o.bytes(&bytes);
                    })
                }
                Chunk::Timeout => system::choice(&mut out, 1),
                Chunk::Eof(cut) => out.u32(2).record(|o| o.0.push(cut.into())),
            }
        }
        5 => s.action(Action::Resize(size(&mut input)?))?,
        6 => s.action(Action::Signal(
            case(&mut input)?.0 as u32,
            case(&mut input)?.0 == 1,
        ))?,
        7 => s.stop(0),
        8 => {
            let done = s.join(number(&mut input)?, stop)?;
            out.option(&done, |o, d| {
                o.record(|o| {
                    system_program::status(o, d.status);
                    o.option(&d.reason, |o, r| system::choice(o, *r));
                    o.0.extend(d.cut.map(u8::from));
                })
            });
        }
        _ => return Err(bad()),
    }
    Ok((out.0, consume))
}
fn failure(mut detail: Detail) -> Reply {
    detail.operation = OPS[0];
    system_program::failure(
        &detail,
        detail
            .failure
            .unwrap_or_else(|| Cause::library(Reason::Failed)),
    )
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn sessions(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let grant = match &site.what {
            What::Sessions(grant, owner) => {
                if *owner.get_or_init(|| self.vm.id) != self.vm.id {
                    return Err("program sessions have to be granted again".into());
                }
                grant
            }
            What::Program(_, Some(grant)) => grant,
            _ => return Err("invalid program session grant".into()),
        };
        let data = Contract::Sessions.abi().1.encode(input, mem)?;
        let op = OPS[member];
        if member == 0 {
            let grant = grant.clone();
            let Ok(request) = request(&data) else {
                return Ok(failure(Detail::before(
                    Stage::Arguments,
                    Cause::library(Reason::InvalidArgument),
                )));
            };
            if let Err(e) = grant.validate(&request) {
                return Ok(failure(*e));
            }
            let Some(seat) = site.gate.readers.reserve(self.vm.resource_owner()) else {
                return Ok(failure(Detail::before(
                    Stage::Queue,
                    Cause::library(Reason::TooLarge),
                )));
            };
            let Some(turn) = self.turn(&site).await else {
                return Ok(Reply::Cancelled);
            };
            // The supervisor keeps this permit through physical cleanup, even
            // when the public handle is revoked before publication.
            let slots = self.vm.st().session_slots.clone();
            let Ok(slot) = slots.try_acquire_owned() else {
                return Ok(failure(Detail::before(
                    Stage::Queue,
                    Cause::library(Reason::TooLarge),
                )));
            };
            let mut dir = None;
            let mut registration = None;
            if let Some(key) = &request.directory {
                let allowed = {
                    let st = self.vm.st();
                    st.strands.get(&self.vm.id).and_then(|strand| {
                        let requested = st.allowed.find(&strand.name, key)?;
                        st.allowed
                            .folders(strand, self.undo)
                            .into_iter()
                            .find(|s| s.id == requested.site.id)
                    })
                };
                let denied = || failure(Detail::before(Stage::Directory, Cause::denied()));
                let Some(folder) = allowed else {
                    return Ok(denied());
                };
                let What::Folder(f, _) = &folder.what else {
                    return Ok(denied());
                };
                let Some(guard) = folder.gate.enter(self.undo, turn.stop.clone(), None) else {
                    return Ok(denied());
                };
                dir = Some(f.root().to_path_buf());
                registration = Some(guard);
            }
            let work = net::io().spawn_blocking(move || {
                let stop = turn.stop.clone();
                let s = Session::start(&grant, request, dir, move || {
                    let _hold = (&registration, &slot);
                    stop.stopped()
                })?;
                Ok::<_, Box<Detail>>(OpenFile {
                    file: Device::Session(Box::new(s)),
                    _registration: Arc::new(turn.idle()),
                })
            });
            let file = match work.await.map_err(|e| e.to_string())? {
                Ok(file) => file,
                Err(e) => return Ok(failure(*e)),
            };
            if file._registration.stop.stopped() {
                return Ok(Reply::Cancelled);
            }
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
        let id = Input::new(&data).i64().ok_or("missing session number")?;
        let found = site
            .gate
            .readers
            .find(self.vm.resource_owner(), site.id, id)
            .filter(|h| h.belongs(&self.readers.0));
        if member == 9 {
            if let Some(h) = found {
                h.close()
            }
            return Ok(Reply::Done(vec![]));
        }
        let Some(handle) = found else {
            return Ok(super::super::failure(op, 14, None));
        };
        let Some(held) = handle.value.idle.lock().unwrap().take() else {
            return Ok(super::super::failure(op, 5, None));
        };
        let mut loan = Loan {
            handle,
            held: Some(held),
        };
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let work = net::io().spawn_blocking(move || {
            let file = loan.held.as_mut().unwrap();
            let Device::Session(s) = &mut file.file else {
                unreachable!()
            };
            let stop =
                || turn.stop.stopped() || loan.handle.closed() || file._registration.stop.stopped();
            if stop() {
                return None;
            }
            let (reply, next) = answer(s, member, &data[8..], stop).unwrap_or_else(|e| {
                let amount = if member == 2 {
                    Input::new(&data[8..]).count().map(|n| n as u64)
                } else {
                    None
                };
                (problem(op, e, amount, None), None)
            });
            if stop() {
                return None;
            }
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
