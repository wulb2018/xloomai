use super::*;
use crate::release::launcher::{Action, Launcher, Proposal, State};
use endpoint::{closed, denied};

impl Runtime {
    pub fn allow_launcher(
        &self,
        strand: &str,
        key: &str,
        launcher: Arc<Launcher>,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant launchers".into());
        }
        self.install_allowed(strand, key, What::Launcher(launcher), false, wait)
    }
}
fn emit(o: &mut Output, p: &Proposal) {
    o.record(|o| {
        o.string(&p.operation).string(&p.product);
        system::choice(o, p.previous.into());
        system::choice(o, p.candidate.into());
        o.string(&p.from_version)
            .string(&p.to_version)
            .bytes(&p.digest)
            .bytes(&p.permissions)
            .i64(p.config as u64);
    });
}
fn state(o: &mut Output, s: &State) {
    o.record(|o| {
        emit(o, &s.proposal);
        o.i64(s.revision as u64);
        system::choice(o, s.phase as u32);
        system::choice(o, s.active.into());
        o.i64(s.config as u64);
        for v in [s.snapshot, s.staged_config] {
            o.option(&v, |o, n| {
                o.i64(*n as u64);
            });
        }
    });
}
fn execute(l: &Launcher, member: usize, data: &[u8], stop: &Stop) -> ResultIo<Vec<u8>> {
    let mut input = Input::new(data);
    let mut out = Output(vec![0]);
    if stop.stopped() {
        return Err(closed());
    }
    if member == 0 {
        let operation = input.string().ok_or_else(bad)?;
        state(&mut out, &l.read(&operation).map_err(|_| denied())?);
    } else {
        let mut i = section(&mut input)?;
        let p = Proposal {
            operation: i.string().ok_or_else(bad)?,
            product: i.string().ok_or_else(bad)?,
            previous: case(&mut i)?.0.try_into().map_err(|_| bad())?,
            candidate: case(&mut i)?.0.try_into().map_err(|_| bad())?,
            from_version: i.string().ok_or_else(bad)?,
            to_version: i.string().ok_or_else(bad)?,
            digest: i.bytes().ok_or_else(bad)?.try_into().map_err(|_| bad())?,
            permissions: i.bytes().ok_or_else(bad)?.try_into().map_err(|_| bad())?,
            config: i.i64().ok_or_else(bad)?,
        };
        let revision = input.i64().ok_or_else(bad)?;
        if member == 1 {
            let e = l.evidence(&p, revision).map_err(|_| denied())?;
            out.record(|o| {
                o.option(&e.approved.then_some(&p), |o, p| emit(o, p));
                o.0.extend([e.trusted as u8, e.consistent as u8]);
                system::choice(o, e.health as u32);
                o.0.push(e.failed.into());
            });
        } else {
            let action = match case(&mut input)?.0 {
                1 => Action::Confirm,
                2 => Action::Stage,
                3 => Action::Backup,
                4 => Action::Convert,
                5 => Action::Switch,
                7 => Action::MarkHealthy,
                8 => Action::Commit,
                9 => Action::Restore,
                10 => Action::Discard,
                _ => return Err(bad()),
            };
            let next = l
                .advance_checked(&p, revision, action, &|| stop.stopped())
                .map_err(|_| io::Error::other(gui::PlatformError("inspect_installation")))?;
            state(&mut out, &next);
        }
    }
    Ok(out.0)
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn launcher(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Launcher(l) = &site.what else {
            return Err("invalid launcher grant".into());
        };
        let l = l.clone();
        let op = ["launcher.read", "launcher.evidence", "launcher.advance"][member];
        let data = Contract::Launcher.abi().1.encode(input, mem)?;
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let stop = turn.stop.clone();
        let work = net::io().spawn_blocking(move || {
            let result = execute(&l, member, &data, &turn.stop);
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
        Ok(result
            .map(Reply::Done)
            .unwrap_or_else(|e| Reply::Done(problem(op, e, None, None))))
    }
}
