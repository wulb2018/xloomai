use super::*;
use endpoint::{closed, denied};
fn error(op: &'static str, e: io::Error) -> Reply {
    Reply::Done(problem(op, e, None, None))
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn channel(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let (contract, ops, owner): (Contract, &[&'static str], _) = match &site.what {
            What::Audio(_) => (
                Contract::Audio,
                &["audio.open", "audio.capture", "audio.play", "audio.close"],
                None,
            ),
            What::Camera(p) => (
                Contract::Camera,
                &["camera.open", "camera.next", "camera.close"],
                Some(&p.owner),
            ),
            What::Ports(p) => (
                Contract::Ports,
                &["ports.open", "ports.read", "ports.write", "ports.close"],
                Some(&p.owner),
            ),
            What::Graphics(p) => (
                Contract::Graphics,
                &[
                    "graphics.open",
                    "graphics.adapter",
                    "graphics.next",
                    "graphics.present",
                    "graphics.fence",
                    "graphics.close",
                ],
                Some(&p.owner),
            ),
            _ => return Err("invalid channel grant".into()),
        };
        let close = member == ops.len() - 1;
        if owner.is_some_and(|o| *o.get_or_init(|| self.vm.id) != self.vm.id) {
            return Ok(if close {
                Reply::Done(vec![])
            } else {
                error(ops[member], denied())
            });
        }
        let data = contract.abi().1.encode(input, mem)?;
        if member == 0 {
            let Some(seat) = site.gate.readers.reserve(self.vm.resource_owner()) else {
                return Ok(error(ops[0], io::ErrorKind::ResourceBusy.into()));
            };
            let Some(turn) = self.turn(&site).await else {
                return Ok(Reply::Cancelled);
            };
            let stop = turn.stop.clone();
            let grant = site.clone();
            let work = net::io().spawn_blocking(move || {
                if turn.stop.stopped() {
                    return Err(closed());
                }
                let file = match &grant.what {
                    What::Graphics(g) => {
                        Device::Surface(Some(surface::Session::open(g, &data, &|| {
                            turn.stop.stopped()
                        })?))
                    }
                    What::Audio(p) => Device::Audio(Box::new(voice::Channel::open(p, &data)?)),
                    What::Camera(p) => {
                        Device::Camera(Box::new(camera::open(p.clone(), &data, &|| {
                            turn.stop.stopped()
                        })?))
                    }
                    What::Ports(p) => Device::Port(Box::new(ports::Connection::open(
                        p.clone(),
                        &data,
                        &|| turn.stop.stopped(),
                    )?)),
                    _ => return Err(denied()),
                };
                Ok(OpenFile {
                    file,
                    _registration: Arc::new(turn.idle()),
                })
            });
            let Some(result) = stop.until(work).await else {
                return Ok(Reply::Cancelled);
            };
            let file = match result.map_err(|e| e.to_string())? {
                Ok(v) => v,
                Err(e) => return Ok(error(ops[0], e)),
            };
            let slot = FileSlot {
                site: site.id,
                gate: site.gate.clone(),
                idle: Mutex::new(Some(file)),
            };
            let Some(h) = seat.publish(&self.readers.0, slot, || {
                site.gate.open() && !self.stop.stopped()
            }) else {
                return Ok(Reply::Cancelled);
            };
            let mut out = Output(vec![0]);
            out.i64(h.id() as u64);
            self.delivery = Some(Delivery(Some(Pending::Open(h))));
            return Ok(Reply::Done(out.0));
        }
        let id = Input::new(&data).i64().ok_or("missing stream number")?;
        let found = site
            .gate
            .readers
            .find(self.vm.resource_owner(), site.id, id)
            .filter(|h| h.belongs(&self.readers.0));
        if close {
            if let Some(h) = found {
                h.close()
            }
            return Ok(Reply::Done(vec![]));
        }
        let op = ops[member];
        let Some(handle) = found else {
            return Ok(error(op, closed()));
        };
        let Some(held) = handle.value.idle.lock().unwrap().take() else {
            return Ok(error(op, io::ErrorKind::ResourceBusy.into()));
        };
        let mut loan = Loan {
            handle,
            held: Some(held),
        };
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let stop = turn.stop.clone();
        let work = net::io().spawn_blocking(move || {
            let cancelled = || turn.stop.stopped() || loan.handle.closed();
            let result = match &mut loan.held.as_mut().unwrap().file {
                Device::Surface(Some(s)) => s.operate(member, &data[8..], &cancelled),
                Device::Audio(ch) => ch.operate(member, &data[8..], &cancelled),
                Device::Camera(stream) => camera::next(stream, &data[8..], &cancelled),
                Device::Port(ch) => ch.operate(member, &data[8..], &cancelled),
                _ => Err(denied()),
            };
            (turn, loan, result)
        });
        let Some(done) = stop.until(work).await else {
            return Ok(Reply::Cancelled);
        };
        let (turn, loan, result) = done.map_err(|e| e.to_string())?;
        if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
            return Ok(Reply::Cancelled);
        }
        let (bytes, next) = match result {
            Ok(v) => v,
            Err(e) => return Ok(error(op, e)),
        };
        self.delivery = Some(Delivery(Some(Pending::Borrow(loan, next))));
        Ok(Reply::Done(bytes))
    }
}
