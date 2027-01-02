//! 接口槽号与成员号不同。提供时复制并检查函数表，使用时先取得同一代的调用权。
use super::*;

struct Target {
    id: StrandId,
    caller: Arc<CallQueue>,
    queue: Arc<CallQueue>,
    this: usize,
    entry: usize,
    back: Option<usize>,
    /// 测试里看着它的 `act`，以及这个 `act` 写没写 `commutes`。
    watch: Option<(Arc<testing::Watch>, bool)>,
}
impl Call<'_> {
    pub(super) fn provide(&mut self, index: usize, ptr: usize) -> Result<(), String> {
        let mut st = self.vm.st();
        let f = st.strands.get_mut(&self.vm.id).unwrap();
        // 写了 `many` 的在另一张表里，序号要分开数。
        let order = &self.vm.spec.many.order;
        let many = order.get(index).copied().unwrap_or(false);
        let same = order.iter().take(index).filter(|m| **m == many).count();
        let give = match (many, order.is_empty()) {
            (true, _) => self.vm.spec.many.gives.get(same),
            (_, true) => f.gives.get(index),
            _ => f.gives.get(same),
        };
        let give = give.ok_or("invalid provided port number")?;
        let given = &f.native.as_ref().unwrap().ports;
        if f.state != State::Loading || given.contains_key(&give.key) {
            return Err("provided outside weaving, or provided twice".into());
        }
        let words = guard::copy_in(ptr, give.iface.fields.len() * 8)
            .ok_or("cannot read the interface table")?;
        let entries: Vec<usize> = words
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| usize::from_le_bytes(*b))
            .collect();
        if entries.is_empty()
            || entries.iter().skip(1).any(|&pc| {
                !f.lib.as_ref().is_some_and(|l| l.owns_code(pc))
                    || self.vm.spec.layout(pc, v6::ENTRY).is_err()
            })
        {
            return Err("the interface table has an invalid function address".into());
        }
        let key = give.key.clone();
        f.native
            .as_mut()
            .unwrap()
            .ports
            .insert(key.clone(), entries);
        // 普通的依赖从 `table` 里找提供方，不该找到它。
        if many {
            return Ok(());
        }
        f.table.insert(key.clone(), ptr as *const c_void);
        f.acc.push(Inverse::Withdraw(key));
        Ok(())
    }

    /// `who` 是名单里的一根（xir.md 7.9），没有时由普通的依赖决定。
    fn target(
        &self,
        port: usize,
        member: usize,
        act: bool,
        who: Option<StrandId>,
    ) -> Result<Option<Target>, String> {
        let key = self
            .vm
            .spec
            .needs
            .get(port)
            .ok_or("invalid dependency number")?;
        let (id, caller, queue, this, entry, back, watch) = {
            let st = self.vm.st();
            let f = &st.strands[&self.vm.id];
            let need = match who {
                Some(_) => self.vm.spec.many(port),
                None => f.needs.iter().find(|n| n.key == *key),
            };
            let need = need.ok_or("this dependency is not an interface")?;
            let iface = &need.iface;
            let (slot, field) = iface
                .fields
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(_, f)| !f.ty.starts_with("backward("))
                .nth(member)
                .ok_or("invalid interface member number")?;
            if act != field.ty.starts_with("act(")
                || act
                    && !self
                        .vm
                        .spec
                        .acts
                        .contains(&(key.clone(), field.name.clone()))
            {
                return Err("undeclared `act` or wrong kind of call".into());
            }
            let bound = who.or_else(|| Self::bound(f, key));
            let Some(id) = bound else { return Ok(None) };
            // 由宿主提供的接口没有对应的线，只能经过 cross_wait 调用。
            let Some(provider) = st.strands.get(&id) else {
                return Ok(None);
            };
            if provider.faulted.is_some()
                || provider
                    .plan
                    .native
                    .as_ref()
                    .is_some_and(|m| m.proxy.is_some())
            {
                return Ok(None);
            }
            // 两边写了 `many` 时按接口配对，键名可以不同。
            let give = match (who, &provider.plan.native) {
                (Some(_), Some(m)) => m.gives_many(need).map(|g| &g.key),
                _ => Some(key),
            };
            let ports = provider.native.as_ref().map(|v| &v.ports);
            if who.is_some() {
                self.loans.hold(&st, id)
            }
            let Some(table) = ports.zip(give).and_then(|(p, key)| p.get(key)) else {
                return Ok(None);
            };
            let back = if act {
                Some(*table.get(slot + 1).ok_or("missing `backward`")?)
            } else {
                None
            };
            let native = provider.plan.native.as_ref().filter(|_| act);
            let watch = native.and_then(|m| m.watch.clone());
            (
                id,
                f.calls.clone(),
                provider.calls.clone(),
                table[0],
                *table.get(slot).ok_or("missing entry")?,
                back,
                watch.map(|w| (w, field.ty.ends_with(" commutes"))),
            )
        };
        Ok(Some(Target {
            id,
            caller,
            queue,
            this,
            entry,
            back,
            watch,
        }))
    }

    pub(super) fn bound(f: &Strand, key: &str) -> Option<StrandId> {
        f.committed
            .as_ref()
            .and_then(|c| c.get(key))
            .copied()
            .or_else(|| {
                f.bindings.iter().find_map(|(&i, ids)| {
                    f.plan.during[i]
                        .path
                        .iter()
                        .position(|k| k == key)
                        .map(|j| ids[j])
                })
            })
    }

    pub(super) fn cross(
        &mut self,
        port: usize,
        member: usize,
        args: usize,
        ret: usize,
        act: bool,
    ) -> Result<u64, String> {
        if let Some(remote) = self.remote_target(port) {
            if act {
                return Err("a remote interface does not support `act`".into());
            }
            return self
                .vm
                .clock
                .clone()
                .block_on(self.remote_call(remote, member, args, ret));
        }
        let Some(target) = self.target(port, member, act, None)? else {
            return Ok(1);
        };
        if !self.undo
            && self.vm.st().strands[&target.id]
                .plan
                .native
                .as_ref()
                .is_some_and(|m| m.info.abi_version == v6::VERSION)
        {
            return self
                .vm
                .clock
                .clone()
                .block_on(self.cross_wait(port, member, args, ret, act));
        }
        self.enter(target, args, ret, act)
    }

    /// 不排队等待，直接占着这个线程做完。
    fn enter(&mut self, target: Target, args: usize, ret: usize, act: bool) -> Result<u64, String> {
        let Target {
            ref caller,
            id,
            this,
            entry,
            ..
        } = target;
        let queue = target.queue.clone();
        let Ok(_turn) = (if self.undo {
            queue.enter_cleanup()
        } else {
            queue.enter_from(caller, self.branch)
        }) else {
            return Ok(1);
        };
        let vm = Vm::get(&self.vm.inner, id)?;
        let mut sub = self.child(vm.clone());
        let kept = self.keep_for_undo(&mut sub, act);
        if !matches!(
            self.vm.clock.clone().block_on(sub.drive(
                entry,
                Args::Entry(this, args, ret),
                &mut Chain::default()
            )),
            Ok(0)
        ) {
            return Ok(1);
        }
        let effects = sub.finish()?;
        self.accept(target, args, ret, effects, kept)
    }

    pub(super) async fn cross_wait(
        &mut self,
        port: usize,
        member: usize,
        args: usize,
        ret: usize,
        act: bool,
    ) -> Result<u64, String> {
        if let Some(iface) = self.builtin_net(port) {
            return self.net(&iface, member, args, ret, act).await;
        }
        if let Some(site) = self.site(port) {
            return self.project(site, member, args, ret, act).await;
        }
        if let Some(site) = self.allowed(port) {
            return self.use_allowed(site, port, member, args, ret, act).await;
        }
        if let Some(remote) = self.remote_target(port) {
            if act {
                return Err("a remote interface does not support `act`".into());
            }
            return self.remote_call(remote, member, args, ret).await;
        }
        let Some(target) = self.target(port, member, act, None)? else {
            return Ok(1);
        };
        self.visit(target, args, ret, act).await
    }

    /// `host.many_call`：调用名单里的一根。
    pub(super) async fn many_call(
        &mut self,
        port: usize,
        member: usize,
        who: StrandId,
        args: usize,
        ret: usize,
    ) -> Result<u64, String> {
        if !self.stop.covers(self.vm.id, port, who) {
            return Err("the strand to call is not in a walk that is in progress".into());
        }
        match self.target(port, member, false, Some(who))? {
            Some(target) => self.visit(target, args, ret, false).await,
            None => Ok(1),
        }
    }

    async fn visit(
        &mut self,
        target: Target,
        args: usize,
        ret: usize,
        act: bool,
    ) -> Result<u64, String> {
        let queue = target.queue.clone();
        let Ok(active) = queue.activate() else {
            if self.undo {
                return self.enter(target, args, ret, act);
            }
            return Ok(1);
        };
        let vm = Vm::get(&self.vm.inner, target.id)?;
        let mut sub = self.child(vm);
        let kept = self.keep_for_undo(&mut sub, act);
        let stop = sub.stop.clone();
        stop.watch(&active, async {
            let Ok(mut chain) = Chain::enter(queue, sub.vm.spec.info.stateless, &stop).await else {
                return Ok(1);
            };
            let result = sub
                .drive(
                    target.entry,
                    Args::Entry(target.this, args, ret),
                    &mut chain,
                )
                .await;
            if result != Ok(0) {
                sub.rollback().await;
                return Ok(1);
            }
            self.accept(target, args, ret, sub.finish()?, kept)?;
            Ok(u64::from(stop.stopped()))
        })
        .await
    }

    /// `act` 的参数、结果和它执行时造出来的值，backward 还要用，由撤销账本拿着，撤完或者作废就放掉。
    fn keep_for_undo(&mut self, sub: &mut Call<'_>, act: bool) -> Vec<Arc<Heap>> {
        if !act {
            return vec![];
        }
        // 没有另外给主人的旧镜像，参数和结果放在线的主人名下。
        let given = self.keeper.take().map(|k| k.1);
        sub.temp = Heap::new(self.vm.heap.live.clone());
        given.into_iter().chain([sub.temp.clone()]).collect()
    }

    fn accept(
        &mut self,
        target: Target,
        args: usize,
        ret: usize,
        mut effects: Effects,
        kept: Vec<Arc<Heap>>,
    ) -> Result<u64, String> {
        let Target {
            id,
            queue,
            this,
            back,
            watch,
            ..
        } = target;
        if let Some(pc) = back {
            let did = watch.map(|(w, commutes)| w.did(commutes));
            let weak = Arc::downgrade(&self.vm.inner);
            let caller_id = self.vm.id;
            let generation = queue.clone();
            effects.record_async(move || async move {
                let Some(inner) = weak.upgrade() else { return };
                let run = async {
                    let _turn = if generation.is_open() {
                        Some(
                            generation
                                .ticket()
                                .await
                                .map_err(|_| "the provider has stopped")?,
                        )
                    } else {
                        None
                    };
                    let _cleanup = if _turn.is_none() {
                        Some(
                            generation
                                .enter_cleanup()
                                .map_err(|_| "the provider was deactivated")?,
                        )
                    } else {
                        None
                    };
                    {
                        let st = Locked::new(&inner);
                        let f = st.strands.get(&id).ok_or("the provider was removed")?;
                        if !Arc::ptr_eq(&f.calls, &generation) || f.faulted.is_some() {
                            return Err("the provider was replaced or broke".into());
                        }
                    }
                    let vm = Vm::get(&inner, id)?;
                    let _undoing = vm.heap.live.undoing();
                    let mut undo = Call::new(vm);
                    undo.undo = true;
                    if undo
                        .drive(pc, Args::Entry(this, args, ret), &mut Chain::default())
                        .await?
                        != 0
                    {
                        return Err("`backward` returned a value other than zero".into());
                    }
                    Ok::<(), String>(())
                };
                if let Err(e) = run.await {
                    if let Ok(caller) = Vm::get(&inner, caller_id) {
                        caller.log(format!("`backward` was not finished: {e}"))
                    }
                }
                drop((kept, did))
            });
        }
        self.journal.effects.append(effects);
        self.publish_branch();
        Ok(0)
    }
}
