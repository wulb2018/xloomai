use super::*;
use crate::devices::{Device, Discovery, Notice, State};
use std::sync::atomic::Ordering;

impl Runtime {
    pub fn allow_discovery(
        &self,
        strand: &str,
        key: &str,
        bus: Arc<Discovery>,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() || bus.claimed.swap(true, Ordering::AcqRel) {
            return Err("offline, or the device list grant was already used".into());
        }
        self.install_allowed(strand, key, What::Discovery(bus), false, wait)
    }
}
pub(super) fn fields(o: &mut Output, d: &Device) {
    system::choice(o, d.kind as u32);
    o.bytes(&d.token).i64(d.generation as u64);
}
fn snapshot(s: &State, member: usize, after: i64) -> Vec<u8> {
    let mut out = Output(vec![0]);
    match member {
        0 => out.record(|o| {
            let p = s.power;
            o.option(&p.external, |o, v| o.0.push((*v).into()));
            o.option(&p.battery_milli, |o, n| {
                o.i64((*n).into());
            });
            o.option(&p.saving, |o, v| o.0.push((*v).into()));
        }),
        1 => out.record(|o| {
            o.i64(s.sequence as u64);
            o.0.push(s.awake.into());
            o.list(&s.devices, fields);
        }),
        _ => {
            out.option(&(s.sequence > after).then_some(()), |o, _| {
                o.record(|o| {
                    o.i64(s.sequence as u64);
                    // Only the latest notice is retained. Never replay stale attachments.
                    if s.sequence - after > 1 {
                        system::choice(o, 4);
                        return;
                    }
                    match &s.notice {
                        Notice::Attached(d) => o.u32(0).record(|o| o.record(|o| fields(o, d))),
                        Notice::Removed(d) => o.u32(1).record(|o| o.record(|o| fields(o, d))),
                        Notice::Sleeping => system::choice(o, 2),
                        Notice::Resumed => system::choice(o, 3),
                        Notice::Overflow => system::choice(o, 4),
                    }
                })
            });
        }
    }
    out.0
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn discover(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Discovery(bus) = &site.what else {
            return Err("invalid device list grant".into());
        };
        let op = ["devices.power", "devices.scan", "devices.next"][member];
        if *bus.owner.get_or_init(|| self.vm.id) != self.vm.id {
            return Ok(Reply::Done(problem(op, endpoint::denied(), None, None)));
        }
        let data = Contract::Discovery.abi().1.encode(input, mem)?;
        let Some(mut turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let mut rx = bus.updates.subscribe();
        let mut after = 0;
        if member == 2 {
            let mut i = Input::new(&data);
            let (Some(seq), Some(ms)) = (i.i64(), i.i64()) else {
                return Err("cannot decode the device cursor".into());
            };
            if seq < 0 || ms < 0 || seq > rx.borrow().sequence {
                return Ok(Reply::Done(problem(op, bad(), None, None)));
            }
            after = seq;
            if ms > 0 && seq == rx.borrow().sequence {
                let wait = {
                    let _guard = net::io().enter();
                    tokio::time::timeout(
                        Duration::from_millis(ms as u64),
                        rx.wait_for(|s| s.sequence > seq),
                    )
                };
                if turn.stop.until(wait).await.is_none() {
                    return Ok(Reply::Cancelled);
                }
            }
        }
        let data = {
            let state = rx.borrow();
            turn.output_valid = Some(state.valid.clone());
            snapshot(&state, member, after)
        };
        if self.interrupted() || !turn.accepts(false) {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(Reply::Done(data))
    }
}
