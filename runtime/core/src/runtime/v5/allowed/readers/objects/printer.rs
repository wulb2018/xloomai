use super::*;
use crate::devices::{PrintState, Printer};
use endpoint::{closed, denied};
use std::sync::atomic::AtomicBool;

impl Runtime {
    pub fn allow_printer(
        &self,
        strand: &str,
        key: &str,
        policy: Printer,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() || !policy.bus.contains(&policy.device) {
            return Err("offline, or the printer changed".into());
        }
        self.install_allowed(strand, key, What::Printer(Arc::new(policy)), false, wait)
    }
}
fn execute(
    p: &Printer,
    member: usize,
    data: &[u8],
    stop: &Stop,
) -> ResultIo<(Vec<u8>, Arc<AtomicBool>)> {
    let mut i = Input::new(data);
    let mut dev = section(&mut i)?;
    let generation = p.device.generation;
    if case(&mut dev)?.0 != p.device.kind as usize
        || dev.bytes().ok_or_else(bad)? != p.device.token
        || dev.i64() != Some(generation)
    {
        return Err(denied());
    }
    let op = i.i64().filter(|n| *n > 0).ok_or_else(bad)?;
    let cancelled = || stop.stopped() || !p.bus.contains(&p.device);
    if cancelled() {
        return Err(closed());
    }
    let request = if member == 0 {
        Some(media::print_page(&mut i, p.budget)?)
    } else {
        None
    };
    let digest = request.as_ref().map(|_| crate::sha256::hex(data));
    if cancelled() {
        return Err(closed());
    }
    let first = p
        .ledger
        .print_intent(generation, op, digest.as_deref(), member == 2)?;
    if cancelled() {
        return Err(closed());
    }
    let result = if !first {
        p.spooler.status(generation, op, &cancelled)?
    } else if let Some((page, image)) = request {
        p.spooler
            .submit(generation, op, page, image, &cancelled)
            .unwrap_or(PrintState::Uncertain)
    } else {
        p.spooler
            .cancel(generation, op, &cancelled)
            .unwrap_or(PrintState::Uncertain)
    };
    let state = p.bus.updates.borrow();
    if !state.devices.contains(&p.device) {
        return Err(closed());
    }
    let mut out = Output(vec![0]);
    system::choice(&mut out, result as u32);
    Ok((out.0, state.valid.clone()))
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn printer(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Printer(p) = &site.what else {
            return Err("invalid print grant".into());
        };
        let op = ["printer.submit", "printer.status", "printer.cancel"][member];
        if *p.owner.get_or_init(|| self.vm.id) != self.vm.id {
            return Ok(Reply::Done(problem(op, denied(), None, None)));
        }
        let data = Contract::Printer.abi().1.encode(input, mem)?;
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let p = p.clone();
        let stop = turn.stop.clone();
        let work = net::io().spawn_blocking(move || {
            let result = execute(&p, member, &data, &turn.stop);
            (turn, result)
        });
        let Some(done) = stop.until(work).await else {
            return Ok(Reply::Cancelled);
        };
        let (mut turn, result) = done.map_err(|e| e.to_string())?;
        if self.interrupted() || turn.stop.stopped() || !turn.accepts(self.undo) {
            return Ok(Reply::Cancelled);
        }
        let bytes = match result {
            Ok((bytes, valid)) => {
                turn.output_valid = Some(valid);
                bytes
            }
            Err(e) => problem(op, e, None, None),
        };
        self.native_delivery = Some(turn);
        Ok(Reply::Done(bytes))
    }
}
