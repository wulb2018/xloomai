use super::*;
use crate::admin::{Change, Diagnostics, Limit, Maintenance, State, Target, Value, View};
use endpoint::{closed, denied};
impl Runtime {
    pub fn allow_inspector(
        &self,
        strand: &str,
        key: &str,
        v: Arc<View>,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() || !v.claim(1) {
            return Err(
                "offline, or the management grant was already used; create the view again".into(),
            );
        }
        self.install_allowed(strand, key, What::Inspector(v), false, wait)
    }
    pub fn allow_maintenance(
        &self,
        strand: &str,
        key: &str,
        v: Arc<Maintenance>,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() || !v.view.claim(2) {
            return Err(
                "offline, or the management grant was already used; create the view again".into(),
            );
        }
        self.install_allowed(strand, key, What::Maintenance(v), false, wait)
    }
    pub fn allow_diagnostics(
        &self,
        strand: &str,
        key: &str,
        v: Arc<Diagnostics>,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() || !v.view.claim(4) {
            return Err(
                "offline, or the management grant was already used; create the view again".into(),
            );
        }
        self.install_allowed(strand, key, What::Diagnostics(v), false, wait)
    }
}
fn number64(i: &mut Input<'_>) -> ResultIo<i64> {
    i.i64().ok_or_else(bad)
}
fn target(i: &mut Input<'_>, t: Target) -> ResultIo<()> {
    let mut item = section(i)?;
    if case(&mut item)?.0 != t.source as usize
        || number64(&mut item)? != t.object
        || number64(&mut item)? != t.generation
    {
        return Err(denied());
    }
    Ok(())
}
fn read_value(i: &mut Input<'_>) -> ResultIo<Value> {
    let (tag, mut item) = case(i)?;
    Ok(match tag {
        0 => {
            let n = item.count().filter(|v| *v <= 65536).ok_or_else(bad)?;
            Value::Setting(item.take(n).ok_or_else(bad)?.to_vec())
        }
        1 => Value::Permission(number64(&mut item)?),
        2 => Value::Attribute(number64(&mut item)?),
        3 => Value::Version(number64(&mut item)?),
        _ => return Err(bad()),
    })
}
fn change(i: &mut Input<'_>, t: Target) -> ResultIo<Change> {
    let mut c = section(i)?;
    let operation = number64(&mut c)?;
    let mut before = section(&mut c)?;
    target(&mut before, t)?;
    let before = State {
        target: t,
        revision: number64(&mut before)?,
        value: read_value(&mut before)?,
    };
    let desired = read_value(&mut c)?;
    let undo_of = match byte(&mut c)? {
        0 => None,
        1 => Some(number64(&mut c)?),
        _ => return Err(bad()),
    };
    Ok(Change {
        operation,
        before,
        desired,
        undo_of,
    })
}
fn put_target(o: &mut Output, t: Target) {
    o.record(|o| {
        system::choice(o, t.source as u32);
        o.i64(t.object as u64).i64(t.generation as u64);
    });
}
fn put_value(o: &mut Output, v: &Value) {
    match v {
        Value::Setting(b) => o.u32(0).record(|o| {
            o.bytes(b);
        }),
        Value::Permission(n) | Value::Attribute(n) | Value::Version(n) => {
            let k = if matches!(v, Value::Permission(_)) {
                1
            } else if matches!(v, Value::Attribute(_)) {
                2
            } else {
                3
            };
            o.u32(k).record(|o| {
                o.i64(*n as u64);
            });
        }
    }
}
fn put_state(o: &mut Output, s: &State) {
    o.record(|o| {
        put_target(o, s.target);
        o.i64(s.revision as u64);
        put_value(o, &s.value);
    });
}
fn opt(o: &mut Output, n: Option<i64>) {
    o.option(&n, |o, v| {
        o.i64(*v as u64);
    });
}
fn put_change(o: &mut Output, c: &Change) {
    o.record(|o| {
        o.i64(c.operation as u64);
        put_state(o, &c.before);
        put_value(o, &c.desired);
        opt(o, c.undo_of);
    });
}
fn cap(o: &mut Output, c: Limit) {
    match c {
        Limit::Unknown => system::choice(o, 0),
        Limit::Unlimited => system::choice(o, 1),
        Limit::Finite(n) => o.u32(2).record(|o| {
            o.i64(n);
        }),
    }
}
fn execute(site: &Site, member: usize, data: &[u8], stop: &Stop) -> ResultIo<Vec<u8>> {
    let mut i = Input::new(data);
    let mut out = Output(vec![0]);
    if stop.stopped() {
        return Err(closed());
    }
    match &site.what {
        What::Inspector(view) => match member {
            0 => {
                let m = view.sample()?;
                for n in [m.memory, m.processes].into_iter().flatten().chain(
                    [m.memory_limit, m.cpu, m.process_limit]
                        .into_iter()
                        .filter_map(|v| {
                            if let Limit::Finite(n) = v {
                                Some(n)
                            } else {
                                None
                            }
                        }),
                ) {
                    if n > i64::MAX as u64 {
                        return Err(bad());
                    }
                }
                out.record(|o| {
                    put_target(o, view.target);
                    o.i64(view.account as u64);
                    system::choice(o, m.status as u32);
                    opt(o, m.memory.map(|n| n as i64));
                    cap(o, m.memory_limit);
                    cap(o, m.cpu);
                    opt(o, m.processes.map(|n| n as i64));
                    cap(o, m.process_limit);
                });
            }
            1 => {
                let mut cursor = section(&mut i)?;
                target(&mut cursor, view.target)?;
                let rows = view.events(
                    view.target,
                    number64(&mut cursor)?,
                    number64(&mut i)?.try_into().map_err(|_| bad())?,
                )?;
                out.record(|o| {
                    put_target(o, view.target);
                    o.list(&rows, |o, e| {
                        o.i64(e.sequence as u64).i64(e.trace as u64);
                        opt(o, e.location);
                        system::choice(o, e.activity as u32);
                        opt(o, e.code);
                    });
                });
            }
            _ => put_state(&mut out, &view.read()?),
        },
        What::Maintenance(w) => {
            if member == 0 {
                w.commit(&change(&mut i, w.view.target)?, &|| stop.stopped())?;
            } else {
                out.option(&w.receipt(number64(&mut i)?)?, put_change);
            }
        }
        What::Diagnostics(d) => {
            target(&mut i, d.view.target)?;
            let n = d.collect(
                d.view.target,
                number64(&mut i)?,
                number64(&mut i)?.try_into().map_err(|_| bad())?,
            )?;
            out.i64(n as u64);
        }
        _ => return Err(denied()),
    }
    Ok(out.0)
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn inspect(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        self.admin_call(
            site,
            member,
            input,
            mem,
            Contract::Inspector,
            ["admin.sample", "admin.events", "admin.read"][member],
        )
        .await
    }
    pub(in crate::runtime::v5::allowed) async fn maintain(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        self.admin_call(
            site,
            member,
            input,
            mem,
            Contract::Maintenance,
            ["admin.commit", "admin.receipt"][member],
        )
        .await
    }
    pub(in crate::runtime::v5::allowed) async fn diagnose(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        self.admin_call(
            site,
            member,
            input,
            mem,
            Contract::Diagnostics,
            ["admin.collect"][member],
        )
        .await
    }
    async fn admin_call(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
        contract: Contract,
        op: &'static str,
    ) -> Result<Reply, String> {
        let owner = match &site.what {
            What::Inspector(v) => &v.owners[0],
            What::Maintenance(w) => &w.view.owners[1],
            What::Diagnostics(d) => &d.view.owners[2],
            _ => return Err("invalid management interface grant".into()),
        };
        if *owner.get_or_init(|| self.vm.id) != self.vm.id {
            return Ok(Reply::Done(problem(op, denied(), None, None)));
        }
        let data = contract.abi().1.encode(input, mem)?;
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let stop = turn.stop.clone();
        let work = net::io().spawn_blocking(move || {
            let result = execute(&site, member, &data, &turn.stop);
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
        Ok(result.map(Reply::Done).unwrap_or_else(|e| {
            let err = match e.kind() {
                io::ErrorKind::InvalidData if op == "admin.events" => {
                    io::Error::other(gui::PlatformError("history_gap"))
                }
                io::ErrorKind::FileTooLarge => {
                    io::Error::other(gui::PlatformError("budget_exceeded"))
                }
                _ => e,
            };
            Reply::Done(problem(op, err, None, None))
        }))
    }
}
