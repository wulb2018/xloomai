//! The host grants each metadata operation separately.
use super::*;
use x_keys::vault::{self, Failure};
#[derive(Default, Clone, Copy)]
pub struct Identity {
    pub principal: bool,
    pub system_roots: bool,
    pub entropy: bool,
}
impl Runtime {
    pub fn allow_identity(
        &self,
        strand: &str,
        key: &str,
        policy: Identity,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant system identities".into());
        }
        self.install_allowed(strand, key, What::Identity(policy), false, wait)
    }
}
fn failure_bytes(reason: Failure) -> Vec<u8> {
    let mut out = Output(vec![1]);
    system::choice(&mut out, reason as u32);
    out.0
}
impl Identity {
    fn execute(self, member: usize, data: &[u8]) -> vault::Result<Vec<u8>> {
        let mut i = Input::new(data);
        let mut out = Output(vec![0]);
        match member {
            0 if self.principal => {
                let p = vault::principal()?;
                out.record(|o| {
                    o.string(&p.authority)
                        .bytes(&p.subject)
                        .u32(p.groups.len() as u32);
                    for group in p.groups {
                        o.bytes(&group);
                    }
                });
            }
            1 if self.system_roots && i.string().as_deref() == Some("system") => {
                let roots = vault::roots()?;
                out.list(&roots, |o, cert| {
                    o.string("system")
                        .bytes(&cert.id)
                        .string(&cert.subject)
                        .string(&cert.issuer)
                        .i64(cert.start as u64)
                        .i64(cert.end as u64);
                });
            }
            2 if self.entropy => {
                let len = i
                    .i64()
                    .filter(|n| (1..=65536).contains(n))
                    .ok_or(Failure::Invalid)?;
                let mut bytes = vec![0; len as usize];
                getrandom::fill(&mut bytes).map_err(|_| Failure::Unavailable)?;
                out.bytes(&bytes);
            }
            _ => return Err(Failure::Denied),
        }
        Ok(out.0)
    }
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn identity(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Identity(policy) = site.what else {
            return Err("invalid identity grant".into());
        };
        let args = Contract::Identity.abi().1.encode(input, mem)?;
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let stop = turn.stop.clone();
        let work = net::io().spawn_blocking(move || {
            let bytes = policy.execute(member, &args).unwrap_or_else(failure_bytes);
            (turn, bytes)
        });
        let Some(done) = stop.until(work).await else {
            return Ok(Reply::Cancelled);
        };
        let (turn, data) = done.map_err(|e| e.to_string())?;
        if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(Reply::Done(data))
    }
}
use x_keys::vault::{Action, Backend, Binding as Context, Change, Journal, Reference, Vault};
pub(in crate::runtime::v5::allowed) struct Access {
    owner: OnceLock<StrandId>,
    vault: Arc<Vault>,
}
impl Access {
    fn grant(vault: Arc<Vault>) -> Arc<Self> {
        Arc::new(Self {
            owner: OnceLock::new(),
            vault,
        })
    }
    fn authorize(&self, caller: StrandId) -> bool {
        *self.owner.get_or_init(|| caller) == caller
    }
}
impl Runtime {
    pub fn allow_credentials(
        &self,
        strand: &str,
        key: &str,
        vault: Arc<Vault>,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant credentials".into());
        }
        self.install_allowed(
            strand,
            key,
            What::Credentials(Access::grant(vault)),
            false,
            wait,
        )
    }
    pub fn allow_administration(
        &self,
        strand: &str,
        key: &str,
        vault: Arc<Vault>,
        wait: Duration,
    ) -> Result<(), String> {
        if self.clock.is_virtual() {
            return Err("offline: cannot grant credential management".into());
        }
        self.install_allowed(
            strand,
            key,
            What::Administration(Access::grant(vault)),
            false,
            wait,
        )
    }
}
fn backend(i: &mut Input<'_>) -> Option<Backend> {
    Some(match case(i).ok()?.0 {
        0 => Backend::Platform,
        1 => Backend::External,
        2 => Backend::Memory,
        3 => Backend::RestrictedFile,
        _ => return None,
    })
}
fn context(i: &mut Input<'_>) -> Option<Context> {
    let mut c = section(i).ok()?;
    Some(Context {
        subject: c.bytes()?,
        authority: c.string()?,
        instance: c.bytes()?,
        caller: c.bytes()?,
        target: c.string()?,
        purpose: c.string()?,
        grant: c.i64()?,
    })
}
fn reference(i: &mut Input<'_>) -> Option<Reference> {
    let mut r = section(i).ok()?;
    Some(Reference {
        slot: r.string()?,
        generation: r.i64()?,
        binding: context(&mut r)?,
        backend: backend(&mut r)?,
    })
}
fn write_reference(o: &mut Output, r: &Reference) {
    o.record(|o| {
        o.string(&r.slot).i64(r.generation as u64);
        let b = &r.binding;
        o.record(|o| {
            o.bytes(&b.subject)
                .string(&b.authority)
                .bytes(&b.instance)
                .bytes(&b.caller)
                .string(&b.target)
                .string(&b.purpose)
                .i64(b.grant as u64);
        });
        system::choice(o, r.backend as u32);
    })
}
fn journal(j: Journal) -> Vec<u8> {
    let mut out = Output(vec![0]);
    out.record(|o| {
        o.record(|o| {
            o.string(&j.change.operation);
            write_reference(o, &j.change.prior);
            system::choice(o, j.change.destination as u32);
            system::choice(o, u32::from(j.change.rotate));
        });
        o.i64(j.revision as u64);
        system::choice(o, j.stage as u32);
        o.option(&j.candidate, write_reference);
        write_reference(o, &j.current);
    });
    out.0
}
fn admin(v: &Vault, member: usize, data: &[u8]) -> vault::Result<Journal> {
    let mut i = Input::new(data);
    let mut c = section(&mut i).map_err(|_| Failure::Invalid)?;
    let change = Change {
        operation: c.string().ok_or(Failure::Invalid)?,
        prior: reference(&mut c).ok_or(Failure::Invalid)?,
        destination: backend(&mut c).ok_or(Failure::Invalid)?,
        rotate: case(&mut c).map_err(|_| Failure::Invalid)?.0 == 1,
    };
    if member == 0 {
        return v.inspect(&change);
    }
    let rev = i.i64().ok_or(Failure::Invalid)?;
    let action = match case(&mut i).map_err(|_| Failure::Invalid)?.0 {
        0 => Action::Stage,
        1 => Action::Verify,
        2 => Action::Switch,
        3 => Action::Restore,
        4 => Action::Discard,
        _ => return Err(Failure::Invalid),
    };
    v.advance(&change, rev, action)
}
impl Call<'_> {
    pub(in crate::runtime::v5::allowed) async fn administration(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Administration(access) = &site.what else {
            return Err("invalid management grant".into());
        };
        if !access.authorize(self.vm.id) {
            return Ok(Reply::Done(failure_bytes(Failure::Denied)));
        }
        let data = Contract::Administration.abi().1.encode(input, mem)?;
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let vault = access.vault.clone();
        let stop = turn.stop.clone();
        let work = net::io().spawn_blocking(move || {
            let result = if turn.stop.stopped() {
                Err(Failure::Denied)
            } else {
                admin(&vault, member, &data)
            };
            (turn, result.map(journal).unwrap_or_else(failure_bytes))
        });
        let Some(result) = stop.until(work).await else {
            return Ok(Reply::Cancelled);
        };
        let (turn, data) = result.map_err(|e| e.to_string())?;
        if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
            return Ok(Reply::Cancelled);
        }
        self.native_delivery = Some(turn);
        Ok(Reply::Done(data))
    }
    pub(in crate::runtime::v5::allowed) async fn credentials(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Credentials(access) = &site.what else {
            return Err("invalid credential grant".into());
        };
        let denied = || Reply::Done(failure_bytes(Failure::Denied));
        if !access.authorize(self.vm.id) {
            return Ok(if member == 2 {
                Reply::Done(vec![])
            } else {
                denied()
            });
        }
        let data = Contract::Credentials.abi().1.encode(input, mem)?;
        let mut i = Input::new(&data);
        let (r, seat) = if member == 0 {
            let Some(r) = reference(&mut i) else {
                return Ok(denied());
            };
            let Some(seat) = site.gate.readers.reserve(self.vm.resource_owner()) else {
                return Ok(Reply::Done(failure_bytes(Failure::Unavailable)));
            };
            (r, Some(seat))
        } else {
            let id = i.i64().ok_or("missing borrow number")?;
            let found = site
                .gate
                .readers
                .find(self.vm.resource_owner(), site.id, id)
                .filter(|h| h.belongs(&self.readers.0));
            if member == 2 {
                if let Some(handle) = found {
                    handle.close()
                }
                return Ok(Reply::Done(vec![]));
            }
            let Some(handle) = found else {
                return Ok(denied());
            };
            let idle = handle.value.idle.lock().unwrap();
            let Some(Device::Credential(r)) = idle.as_ref().map(|f| &f.file) else {
                return Ok(denied());
            };
            if context(&mut i).as_ref() != Some(&r.binding) {
                return Ok(denied());
            }
            ((**r).clone(), None)
        };
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let vault = access.vault.clone();
        let stop = turn.stop.clone();
        let work = net::io().spawn_blocking(move || {
            let status = if turn.stop.stopped() {
                Err(Failure::Denied)
            } else {
                vault.check(&r)
            };
            (turn, r, status)
        });
        let Some(done) = stop.until(work).await else {
            return Ok(Reply::Cancelled);
        };
        let (turn, r, status) = done.map_err(|e| e.to_string())?;
        if turn.stop.stopped() || !turn.accepts(self.undo) || self.interrupted() {
            return Ok(Reply::Cancelled);
        }
        if let Err(e) = status {
            return Ok(Reply::Done(failure_bytes(e)));
        }
        if let Some(seat) = seat {
            let slot = FileSlot {
                site: site.id,
                gate: site.gate.clone(),
                idle: Mutex::new(Some(OpenFile {
                    file: Device::Credential(Box::new(r)),
                    _registration: Arc::new(turn.idle()),
                })),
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
        } else {
            self.native_delivery = Some(turn);
            Ok(Reply::Done(vec![0, 1]))
        }
    }
}
