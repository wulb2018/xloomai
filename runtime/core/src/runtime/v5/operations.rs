use super::*;
use std::{future::Future, task::Poll};

impl Limit {
    pub(super) fn over(&self) -> bool {
        self.exceeded.load(Ordering::Acquire) || self.budget.remaining_time().is_err()
    }
}

/// 内存里不是 0 的 `Bool` 都当作 1。
fn normalize(bools: &[usize], bytes: &mut [u8]) {
    for &i in bools {
        bytes[i] = u8::from(bytes[i] != 0)
    }
}

/// 用空格隔开的几个词，和 `texts` 指向的同样多的 `String`，一一对应。
fn pairs(words: (u64, u64), texts: usize) -> Result<Vec<(String, String)>, String> {
    let words = text(words.0, words.1)?;
    let pair = |(i, word): (usize, &str)| {
        let slot = guard::copy_in(texts + 16 * i, 16).ok_or("invalid text address")?;
        let (ptr, len) = slot.split_at(8);
        let number = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap());
        Ok((word.to_owned(), text(number(ptr), number(len))?))
    };
    words.split(' ').enumerate().map(pair).collect()
}

impl Call<'_> {
    pub(super) fn interrupted(&self) -> bool {
        self.stop.stopped()
            || self.branch.is_some_and(Branch::cancelled)
            || self.limits.iter().any(|b| b.over())
    }

    pub(super) fn operation(&mut self, op: &'static str, a: &mut abi::Args) -> Result<(), String> {
        let [x, y, z, w, s, _] = *a;
        if self.transferring
            && !matches!(
                op,
                "state"
                    | "owner_strand"
                    | "owner_call"
                    | "owner_new"
                    | "owner_free"
                    | "owner_enter"
                    | "owner_next"
                    | "owner_leave"
                    | "owner_keep"
                    | "alloc"
                    | "free"
                    | "report"
                    | "fail"
                    | "cancel"
                    | "loop"
                    | "now"
                    | "mono"
            )
            && !op.starts_with("native.")
        {
            return Err(format!("{op} is not allowed while handing over `keep`"));
        }
        if op.ends_with(".wait") {
            return self.wait_op(op, a);
        }
        if self.interrupted() {
            match op {
                "call" | "act" | "many_call" | "sleep" | "field_wait" => {
                    a[0] = 1;
                    return Ok(());
                }
                "together" => {
                    a[0] = (-2_i64) as u64;
                    return Ok(());
                }
                "pay" => {
                    a[0] = 2;
                    return Ok(());
                }
                _ => {}
            }
        }
        match op {
            "weave" | "remove" | "tool" | "serve" | "tool_json" | "draft" | "approve"
            | "expect_fail" => {
                a[0] = self.vm.clock.clone().block_on(self.testing(op, *a))?;
            }
            "now" => a[0] = self.vm.now_ns() as u64,
            "mono" => a[0] = self.vm.mono_ns() as u64,
            "state" => {
                a[0] = match self.snapshot {
                    None => self.vm.state as u64,
                    Some(0) => return Err("a branch read state without a snapshot".into()),
                    Some(p) => p as u64,
                }
            }
            "hold" => self.holds = self.holds.checked_add(1).ok_or("too many nested `hold`")?,
            "hold_end" => self.holds = self.holds.checked_sub(1).ok_or("hold_end without hold")?,
            "owner_strand" | "owner_call" | "owner_new" | "owner_free" | "owner_enter"
            | "owner_next" | "owner_leave" | "owner_keep" | "owner_undo" | "fresh" => {
                self.owners(op, a)?
            }
            "alloc" => a[0] = self.owner(x)?.alloc(y as usize, z as usize)? as u64,
            // 值可能直接指向镜像里的常量，那不用放。
            "free" => match self.owner(x)?.free(y as usize) {
                Err(_) if self.vm.in_image(y as usize) => {}
                done => done?,
            },
            "log" => self.vm.log(text(x, y)?),
            "report" => self.report = Some(text(x, y)?),
            "fail" => return Err(text(x, y)?),
            "cancel" => self.cancelled = true,
            "loop" => {
                pulse::answered();
                self.cancelled = self.interrupted() || self.stop.closing();
            }
            "provide" => self.provide(x as usize, y as usize)?,
            "call" | "act" => {
                a[0] = self.cross(x as usize, y as usize, z as usize, w as usize, op == "act")?
            }
            "many" => {
                let walk = self.vm.st().walk(self.vm.id, x as usize)?;
                self.stop.walk(walk.entry(x as usize));
                self.walks.push(walk)
            }
            "many_next" => a[0] = self.many_next()?,
            "many_end" => {
                self.walks.pop().ok_or("many_end without many")?;
                self.stop.walked()
            }
            "many_call" => {
                let clock = self.vm.clock.clone();
                let run = self.many_call(x as usize, y as usize, z, w as usize, s as usize);
                a[0] = clock.block_on(run)?
            }
            "trial" => a[0] = self.journal.begin(),
            "trial_ok" | "trial_undo" => self.journal.end(x, op == "trial_ok")?,
            "field_read" | "field_write" => {
                self.field(x as usize, y as usize, z as usize, op == "field_write")?
            }
            "field_wait" => {
                let limit = u64::try_from(w as i64).ok().map(Duration::from_nanos);
                a[0] = self.field_block((x as usize, y as usize), z as usize, limit, s as usize)?
            }
            "reweave" => a[0] = self.reweave(x, y, z as usize)?,
            "reweave_error" => a[0] = self.reweave_error(x as usize)?,
            "inserted" => a[0] = self.inserted()?,
            "after_quiet" | "undo" => self.defer(op, x as usize, y as usize)?,
            "timer" => {
                let token = self.vm.st().strands[&self.vm.id].token;
                let waker = self.waker.clone();
                if waker.is_none() && token == 0 {
                    return Err("timer without an activation token".into());
                }
                let delay = Duration::from_nanos((x as i64).max(0) as u64);
                let waker = waker.unwrap_or_else(|| Waker::from(Arc::new(steps::Token(token))));
                let now = self.vm.clock.instant();
                let alarm = self.vm.clock.notify_at(now + delay, waker);
                let mut st = self.vm.st();
                let v = st
                    .strands
                    .get_mut(&self.vm.id)
                    .and_then(|s| s.native.as_mut())
                    .ok_or("the strand of the timer was removed")?;
                v.alarms.retain(|a| a.is_pending());
                v.alarms.push(alarm);
            }
            "sleep" => {
                let mut delay = Duration::from_nanos((x as i64).max(0) as u64);
                for limit in &self.limits {
                    if let Some(max) = limit
                        .budget
                        .remaining_time()
                        .unwrap_or(Some(Duration::ZERO))
                    {
                        delay = delay.min(max)
                    }
                }
                let done = match self.branch {
                    Some(b) if !self.vm.clock.is_virtual() => b.wait(delay),
                    _ => {
                        self.vm.clock.block_on(self.vm.clock.sleep(delay));
                        true
                    }
                };
                a[0] = u64::from(!done || self.interrupted());
            }
            "charge" => {
                for b in &self.limits {
                    if b.budget.charge(x).is_err() {
                        b.exceeded.store(true, Ordering::Release);
                        b.stop.cancel()
                    }
                }
                a[0] = u64::from(self.interrupted());
            }
            "pay" => a[0] = self.pay(x as i64, y as i64, z as usize, w as usize)?,
            "together" => a[0] = self.together(x as usize, y as usize, z as usize, w as usize)?,
            _ => self.native(op, a)?,
        }
        Ok(())
    }

    fn bound_field(&self, key: &str) -> Result<crate::Field, String> {
        let st = self.vm.st();
        let p = &st.strands[&self.vm.id].plan;
        p.fields
            .iter()
            .chain(&p.inputs)
            .find(|f| f.name() == key)
            .cloned()
            .ok_or_else(|| "the membrane field is not bound".into())
    }

    /// 等字段和 `old` 处的值不同，新值写进 `dst`。`0` 变了，`1` 被取消，`2` 超时。
    pub(super) async fn field_wait(
        &mut self,
        (i, j): (usize, usize),
        old: usize,
        limit: Option<Duration>,
        dst: usize,
    ) -> Result<u64, String> {
        let spec = self.vm.spec.clone();
        let (key, _) = spec.fields.get(&(i, j)).ok_or("unknown membrane field")?;
        let field = self.bound_field(key)?;
        let old = guard::copy_in(old, field.width())
            .ok_or("invalid address for the old value of a membrane field")?;
        let result = {
            let change = field.changed(&old, |bytes| normalize(&spec.bools[key], bytes));
            let mut change = std::pin::pin!(change);
            let mut alarm = std::pin::pin!(self.vm.clock.sleep(limit.unwrap_or_default()));
            // 先比较再看时间，时限为 0 也会看一眼。
            let either = std::future::poll_fn(|cx| match change.as_mut().poll(cx) {
                Poll::Ready(value) => Poll::Ready(Some(value)),
                Poll::Pending if limit.is_some() => alarm.as_mut().poll(cx).map(|()| None),
                Poll::Pending => Poll::Pending,
            });
            self.stop.until(either).await
        };
        match result {
            None => Ok(1),
            _ if self.interrupted() => Ok(1),
            Some(None) => Ok(2),
            Some(Some(value)) => copy_out(dst, &value?).map(|()| 0),
        }
    }

    /// 阻塞写法。等待不能一直占着线程，否则线拆不出去，所以分段等。
    fn field_block(
        &mut self,
        at: (usize, usize),
        old: usize,
        limit: Option<Duration>,
        dst: usize,
    ) -> Result<u64, String> {
        const SLICE: Duration = Duration::from_millis(50);
        let clock = self.vm.clock.clone();
        let end = limit.map(|t| clock.instant() + t);
        loop {
            if self.stop.closing() {
                return Ok(1);
            }
            let left = end.map(|t| t.saturating_duration_since(clock.instant()));
            let last = clock.is_virtual() || left.is_some_and(|t| t <= SLICE);
            let slice = if last { left } else { Some(SLICE) };
            let status = clock.block_on(self.field_wait(at, old, slice, dst))?;
            if status != 2 || last {
                return Ok(status);
            }
        }
    }

    fn field(&mut self, i: usize, j: usize, ptr: usize, write: bool) -> Result<(), String> {
        let (key, allowed) = self
            .vm
            .spec
            .fields
            .get(&(i, j))
            .ok_or("unknown membrane field")?;
        let field = self.bound_field(key)?;
        if !write {
            let mut bytes = field.try_read()?;
            normalize(&self.vm.spec.bools[key], &mut bytes);
            return copy_out(ptr, &bytes);
        }
        if !allowed {
            return Err("no write access was taken".into());
        }
        // 空记录没有要覆盖的字节，也无需登记复原。
        if field.width() == 0 {
            return Ok(());
        }
        let input = guard::copy_in(ptr, field.width())
            .ok_or("invalid source address of a membrane field")?;
        let inner = Arc::downgrade(&self.vm.inner);
        let id = self.vm.id;
        let field_name = key.clone();
        field.assign(&mut self.journal.effects, &input, move || {
            if let Some(inner) = inner.upgrade() {
                Locked::new(&inner).events.push(Event::Drift {
                    id,
                    field: field_name,
                })
            }
        })
    }

    /// 换掉自己（xir.md 7.6）。只检查和登记，不通过时旧版本不受影响。
    fn reweave(&mut self, path: u64, len: u64, why: usize) -> Result<u64, String> {
        let path = text(path, len)?;
        if self.vm.spec.test.is_some() || self.vm.clock.is_virtual() {
            return Ok(1);
        }
        match swap::request(&self.vm.inner, self.vm.id, &path) {
            Ok(ticket) => {
                self.journal.effects.on_commit(move || ticket.commit());
                Ok(0)
            }
            Err(refusal) => {
                let (code, msg) = refusal.code();
                msg.map_or(Ok(()), |msg| self.explain(why, msg))?;
                Ok(code.into())
            }
        }
    }

    /// 替换别的线，等到换完。`keys` 是用空格隔开的依赖名，`paths` 指向同样多的 `String`。
    /// 代码写在 `out`，原因写在 `out + 8`。返回 `1` 表示被取消。
    pub(super) async fn replace(
        &mut self,
        keys: (u64, u64),
        paths: usize,
        out: usize,
        retain: bool,
    ) -> Result<u64, String> {
        let changes = pairs(keys, paths)?;
        let (inner, id, chain) = (self.vm.inner.clone(), self.vm.id, self.stop.walks());
        let run = |wakeups| manage::replace(inner, wakeups, id, chain, changes);
        self.manage(run, out, retain, "replace other strands").await
    }

    /// 插入、拆出线（xir.md 7.8）。`kinds` 是用空格隔开的 `insert`、`retire`，`texts` 指向同样多的 `String`。
    pub(super) async fn plug(
        &mut self,
        kinds: (u64, u64),
        texts: usize,
        out: usize,
        retain: bool,
    ) -> Result<u64, String> {
        let changes = pairs(kinds, texts)?;
        let (inner, id) = (self.vm.inner.clone(), self.vm.id);
        let from = manage::From {
            callers: self.stop.callers(),
            walks: self.stop.walks(),
        };
        let run = |wakeups| manage::plug(inner, wakeups, id, from, changes);
        self.manage(run, out, retain, "insert or retire strands")
            .await
    }

    /// 名单里的下一根，已经断线的跳过，0 是没有了。
    fn many_next(&mut self) -> Result<u64, String> {
        let walk = self.walks.last_mut().ok_or("many_next without many")?;
        while let Some(id) = walk.advance() {
            if self.vm.st().strands.get(&id).is_some_and(Strand::up) {
                return Ok(id);
            }
        }
        Ok(0)
    }

    /// 能动别的线时执行 `run`，结果写在 `out`。返回 1 表示被取消。
    async fn manage<F: Future<Output = Result<(), swap::Refusal>>>(
        &mut self,
        run: impl FnOnce(Arc<Wakeups>) -> F,
        out: usize,
        retain: bool,
        what: &str,
    ) -> Result<u64, String> {
        let refusal = if self.vm.spec.test.is_some() || self.vm.clock.is_virtual() {
            Some(swap::Refusal::Denied)
        } else if retain {
            // 换线要等本线让出执行权，这里又不让，会互相等下去。
            let msg = format!("cannot {what} in `trial`, `hold` or an undo");
            Some(swap::Refusal::Conflict(msg))
        } else if self.stop.routed() {
            // 换线前要等所有请求做完，包括发起它的这一个。
            let msg = "an HTTP request or a remote call is in progress; replace after it is done";
            Some(swap::Refusal::Conflict(msg.into()))
        } else {
            let wakeups = self.vm.st().images.membranes.wakeups().clone();
            match self.stop.until(run(wakeups)).await {
                None => return Ok(1),
                Some(result) => result.err(),
            }
        };
        self.settled(out, refusal)
    }

    /// 换线、装拆插件的结果：代码写在 `out`，原因写在 `out + 8`。
    fn settled(&self, out: usize, refusal: Option<swap::Refusal>) -> Result<u64, String> {
        let (code, msg) = refusal.map_or((0, None), swap::Refusal::code);
        copy_out(out, &code.to_le_bytes())?;
        msg.map_or(Ok(()), |msg| self.explain(out + 8, msg))?;
        Ok(0)
    }

    /// 这根线插入过、现在还在的线。
    fn inserted(&self) -> Result<u64, String> {
        let names = self.vm.st().inserted(self.vm.id);
        self.temp.strings(names)
    }

    fn reweave_error(&mut self, why: usize) -> Result<u64, String> {
        if self.vm.spec.test.is_some() {
            return Ok(0);
        }
        let slot = self.vm.st().strands[&self.vm.id].swap.clone();
        let failure = slot.lock().unwrap().failure();
        let Some(msg) = failure else { return Ok(0) };
        self.explain(why, msg)?;
        Ok(1)
    }

    /// 把原因写进线给出的 `String`，内容归这次调用。
    fn explain(&self, why: usize, msg: String) -> Result<(), String> {
        let (ptr, len) = self.temp.string(msg)?;
        copy_out(why, &ptr.to_le_bytes())?;
        copy_out(why + 8, &len.to_le_bytes())
    }

    fn defer(&mut self, op: &str, entry: usize, env: usize) -> Result<(), String> {
        self.vm.check_code(entry)?;
        self.vm.spec.layout(entry, v6::THUNK)?;
        let weak = Arc::downgrade(&self.vm.inner);
        let id = self.vm.id;
        let generation = Arc::downgrade(&self.vm.heap);
        let undo = op == "undo";
        let kept = self.keeper.take();
        let run = move || async move {
            // `env` 在它名下，执行完就可以放掉。
            let _kept = kept;
            let mut effects = Effects::default();
            if let Some(inner) = weak.upgrade() {
                if let Ok(vm) = Vm::get(&inner, id) {
                    if !generation.ptr_eq(&Arc::downgrade(&vm.heap)) {
                        return effects;
                    }
                    let _undoing = undo.then(|| vm.heap.live.undoing());
                    let mut call = Call::new(vm.clone());
                    call.undo = undo;
                    match call
                        .drive(entry, Args::Step(env), &mut Chain::default())
                        .await
                    {
                        Ok(0) => match call.finish() {
                            Ok(mut done) => {
                                if !done.take_commits().is_empty() {
                                    vm.fault("`reweave` is not allowed in an undo or an action at a quiet point".into())
                                }
                                effects = done
                            }
                            Err(e) => vm.fault(e),
                        },
                        Ok(rc) => vm.log(format!("a deferred operation returned {rc}")),
                        Err(e) => vm.log(format!("a deferred operation was not finished: {e}")),
                    }
                }
            }
            effects
        };
        if undo {
            self.journal
                .effects
                .record_async(move || async move { run().await.unwind().await })
        } else {
            let clock = self.vm.clock.clone();
            self.journal.effects.after_quiet(move || {
                let effects = clock.block_on(run());
                move || clock.block_on(effects.unwind())
            })
        }
        Ok(())
    }

    fn pay(&mut self, tokens: i64, nanos: i64, func: usize, env: usize) -> Result<u64, String> {
        if tokens < -1 || nanos < -1 {
            return Err("invalid budget".into());
        }
        self.vm.check_code(func)?;
        let mut sub = self.child(self.vm.clone());
        let limit = Arc::new(Limit {
            stop: sub.stop.clone(),
            budget: Budget::with_clock(
                self.vm.clock.clone(),
                u64::try_from(tokens).ok(),
                u64::try_from(nanos).ok().map(Duration::from_nanos),
            ),
            exceeded: AtomicBool::new(false),
        });
        sub.limits.push(limit.clone());
        if limit.over() {
            return Ok(1);
        }
        let result =
            self.vm
                .clock
                .block_on(sub.drive(func, Args::Step(env), &mut Chain::default()));
        if !sub.cancelled {
            if let Err(e) = result {
                return Err(e);
            }
        }
        if limit.over() {
            return Ok(1);
        }
        if sub.cancelled || self.interrupted() {
            return Ok(2);
        }
        if result? != 0 {
            return Err("invalid return value from the `pay` callback".into());
        }
        self.journal.effects.append(sub.finish()?);
        Ok(0)
    }

    fn together(
        &mut self,
        n: usize,
        limit: usize,
        entry: usize,
        env: usize,
    ) -> Result<u64, String> {
        self.vm.check_code(entry)?;
        if self.vm.spec.info.abi_version == v6::VERSION {
            // 同步分支不交还执行权，状态区在整个块期间稳定。
            return self.vm.clock.clone().block_on(self.group_wait(
                steps::Group {
                    count: n,
                    limit,
                    entry,
                    env,
                    snapshot: self.vm.state,
                },
                &mut Chain::default(),
                true,
            ));
        }
        if n > isize::MAX as usize || limit > isize::MAX as usize {
            return Err("invalid number of branches or parallel limit".into());
        }
        let vm = self.vm.clone();
        let temp = self.temp.clone();
        let limits = self.limits.clone();
        let parent = self.branch;
        let result =
            self.journal
                .effects
                .together(n, (limit != 0).then_some(limit), |i, branch| {
                    if parent.is_some_and(Branch::cancelled) {
                        return Err(true);
                    }
                    let mut sub = Call {
                        temp: temp.clone(),
                        branch: Some(branch),
                        branch_root: true,
                        limits: limits.clone(),
                        ..Call::new(vm.clone())
                    };
                    let status = scheduler::block_on(sub.drive(
                        entry,
                        Args::Branch(env, i as u64),
                        &mut Chain::default(),
                    ));
                    let cancelled = sub.cancelled;
                    match status {
                        Ok(rc @ (0 | 1)) => {
                            match sub.finish() {
                                Ok(effects) => branch.append(effects),
                                Err(msg) => branch.fail(msg),
                            }
                            if rc == 0 {
                                Ok(())
                            } else {
                                Err(false)
                            }
                        }
                        Err(_) if cancelled => Err(true),
                        Err(e) => {
                            branch.fail(e);
                            Err(true)
                        }
                        _ => {
                            branch.fail("invalid return value from `branch`");
                            Err(true)
                        }
                    }
                });
        match result {
            Ok(_) => Ok(u64::MAX),
            Err(GroupError::Propagated {
                index,
                error: false,
            }) => Ok(index as u64),
            Err(GroupError::Propagated { error: true, .. }) => Ok((-2_i64) as u64),
            Err(e) => Err(format!("`together` failed: {e:?}")),
        }
    }
}
