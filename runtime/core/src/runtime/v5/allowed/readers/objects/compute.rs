use super::*;
use crate::graphics::{Compute, Kernel};
use endpoint::denied;
impl Runtime {
    pub fn allow_compute(
        &self,
        strand: &str,
        key: &str,
        compute: Compute,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant compute queues".into());
        }
        self.install_allowed(strand, key, What::Compute(Arc::new(compute)), false, wait)
    }
}
fn execute(c: &Compute, member: usize, data: &[u8], stop: &Stop) -> ResultIo<Vec<u8>> {
    let mut out = Output(vec![0]);
    if member == 0 {
        out.option(&c.probe(), |o, info| {
            o.record(|o| {
                system::choice(o, info.backend as u32);
                o.i64(info.upload_bytes as u64).i64(info.max_pixels as u64);
                o.0.push(info.compute.into());
            })
        });
    } else {
        let mut i = Input::new(data);
        let (tag, mut args) = case(&mut i)?;
        let kernel = match tag {
            0 => Kernel::Square,
            1 => Kernel::Installed(args.i64().ok_or_else(bad)?),
            _ => return Err(bad()),
        };
        let count = i
            .count()
            .filter(|n| (1..=65536).contains(n))
            .ok_or_else(bad)?;
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(i32::try_from(i.i64().ok_or_else(bad)?).map_err(|_| bad())?);
        }
        let ms = i.i64().filter(|n| *n >= 0).ok_or_else(bad)?;
        let result = c.dispatch(kernel, &values, Duration::from_millis(ms as u64), &|| {
            stop.stopped()
        })?;
        out.u32(count as u32);
        for value in result {
            out.i64(value as u64);
        }
    }
    Ok(out.0)
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn compute(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Compute(c) = &site.what else {
            return Err("invalid compute grant".into());
        };
        let op = ["compute.probe", "compute.dispatch"][member];
        if *c.owner.get_or_init(|| self.vm.id) != self.vm.id {
            return Ok(Reply::Done(problem(op, denied(), None, None)));
        }
        let data = Contract::Compute.abi().1.encode(input, mem)?;
        // The timeout is the final i64. A late worker retains its drain registration.
        let deadline = if member == 1 {
            let ms =
                i64::from_le_bytes(*data.last_chunk::<8>().ok_or("missing compute time limit")?);
            if ms <= 0 {
                let err = if ms == 0 {
                    io::ErrorKind::TimedOut.into()
                } else {
                    bad()
                };
                return Ok(Reply::Done(problem(op, err, None, None)));
            }
            Some(Duration::from_millis(ms as u64))
        } else {
            None
        };
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let c = c.clone();
        let live = c.live.clone();
        let stop = turn.stop.clone();
        let work = net::io().spawn_blocking(move || {
            let mut turn = turn;
            let active = c.probe().is_some();
            let result = execute(&c, member, &data, &turn.stop);
            if result.is_ok() && active {
                turn.output_valid = Some(c.live.clone());
            }
            (turn, result)
        });
        let Some(done) = stop
            .until(async {
                if let Some(delay) = deadline {
                    let wait = {
                        let _guard = net::io().enter();
                        tokio::time::timeout(delay, work)
                    };
                    wait.await.ok()
                } else {
                    Some(work.await)
                }
            })
            .await
        else {
            return Ok(Reply::Cancelled);
        };
        let Some(done) = done else {
            live.store(false, std::sync::atomic::Ordering::Release);
            return Ok(Reply::Done(problem(
                op,
                io::ErrorKind::TimedOut.into(),
                None,
                None,
            )));
        };
        let (turn, result) = done.map_err(|e| e.to_string())?;
        if self.interrupted() || turn.stop.stopped() || !turn.accepts(self.undo) {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(Reply::Done(
            result.unwrap_or_else(|e| problem(op, e, None, None)),
        ))
    }
}
