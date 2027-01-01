//! 按 XIR 参数记录调用工具。草稿持有原参数及其临时主人，提交消耗它自身。
use super::*;

pub struct ToolOutput {
    pub(super) args: Vec<u8>,
    pub(super) result: Vec<u8>,
    pub(super) _temp: Arc<Heap>,
    /// 结果可能指向镜像里的常量，放掉以前宿主不解除映射。
    pub(super) _lease: Option<Arc<()>>,
    pub(super) draft: Option<Draft>,
}

pub(super) struct Draft {
    pub(super) id: StrandId,
    pub(super) generation: Arc<CallQueue>,
    pub(super) apply: usize,
}

impl ToolOutput {
    /// 槽内嵌套的字符串、列表等指向本次调用的临时主人。
    pub fn bytes(&self) -> &[u8] {
        &self.result
    }
    pub fn is_draft(&self) -> bool {
        self.draft.is_some()
    }
}

impl Runtime {
    pub(super) fn v6_tool(&self, id: StrandId) -> Result<Option<(Vm, Arc<CallQueue>)>, String> {
        let vm = Vm::get(&self.inner, id)?;
        if vm.spec.info.abi_version != v6::VERSION {
            return Ok(None);
        }
        let queue = {
            let inner = self.st();
            let f = inner.strands.get(&id).ok_or("the tool was removed")?;
            if f.state != State::Active
                || !f
                    .native
                    .as_ref()
                    .is_some_and(|n| Arc::ptr_eq(&vm.heap, &n.heap))
            {
                return Err("the tool was deactivated".into());
            }
            f.calls.clone()
        };
        Ok(Some((vm, queue)))
    }

    pub(super) fn start_entry(
        &self,
        vm: Vm,
        queue: Arc<CallQueue>,
        entry: usize,
        this: usize,
        output: ToolOutput,
    ) -> Result<scheduler::Job<Result<ToolOutput, String>>, String> {
        self.start_cancellable(vm, queue, entry, this, output, Stop::default())
    }

    pub(super) fn start_cancellable(
        &self,
        vm: Vm,
        queue: Arc<CallQueue>,
        entry: usize,
        this: usize,
        mut output: ToolOutput,
        stop: Stop,
    ) -> Result<scheduler::Job<Result<ToolOutput, String>>, String> {
        let active = queue.activate().map_err(|_| "the tool was deactivated")?;
        let wake = self.wakeups.clone();
        let id = vm.id;
        Ok(self.clock.spawn(async move {
            // 线停下时只取消停在等待点的调用。已经执行完的照常交出结果（xir.md 6.3）。
            let closing = stop.child(Some(id));
            let mut call = Call::new(vm.clone());
            call.temp = output._temp.clone();
            call.stop = closing.clone();
            let mut chain = Chain::enter(queue, vm.spec.info.stateless, &closing).await?;
            let args = Args::Entry(
                this,
                output.args.as_ptr() as usize,
                output.result.as_mut_ptr() as usize,
            );
            let result = closing
                .watch(&active, call.drive(entry, args, &mut chain))
                .await;
            if stop.stopped() || result != Ok(0) {
                call.rollback().await;
                return Err(result
                    .err()
                    .unwrap_or_else(|| "the tool call failed or was cancelled".to_owned()));
            }
            let mut effects = call.finish()?;
            let mut inner = vm.st();
            let f = inner.strands.get_mut(&id).unwrap();
            output._lease = Some(f.lineage.lease.clone());
            f.settle_ledger(&mut effects, &wake);
            if !effects.is_empty() {
                f.acc.push(Inverse::Host {
                    scope: None,
                    effects,
                })
            }
            let store = inner.store.clone().filter(|_| vm.spec.has_keeps());
            drop(inner);
            if let Some(store) = store {
                store.called(&vm, active.queue());
            }
            Ok(output)
        }))
    }
    fn invoke_v6(
        &self,
        vm: Vm,
        queue: Arc<CallQueue>,
        entry: usize,
        output: ToolOutput,
        limit: Option<Duration>,
    ) -> Result<ToolOutput, String> {
        let id = vm.id;
        let this = vm.state;
        let stop = Stop::default();
        let job = self.start_cancellable(vm, queue, entry, this, output, stop.clone())?;
        let mut result = self.attend(job, limit.map(|l| (l, || stop.cancel())));
        if let (Err(e), Some(limit), true) = (&mut result, limit, stop.stopped()) {
            *e = format!("cancelled after {limit:?}");
        }
        if self
            .st()
            .strands
            .get(&id)
            .is_some_and(|f| f.faulted.is_some())
        {
            self.settle()
        }
        result
    }

    /// 调用 v5/v6 普通工具或产生草稿。参数及返回槽布局由 image_info 的工具签名和类型表决定。
    ///
    /// # Safety
    /// 调用者须按 XIR 第 3 节提供正确的参数记录和返回槽大小。参数内的指针及其可达数据
    /// 在结果释放或提交完成之前必须有效。不得把返回槽中的地址保留到临时主人释放之后。
    pub unsafe fn invoke_tool_v5(
        &self,
        id: StrandId,
        name: &str,
        args: Vec<u8>,
        size: usize,
    ) -> Result<ToolOutput, String> {
        self.invoke_tool_within(id, name, args, size, None)
    }

    /// 同 [`Runtime::invoke_tool_v5`]，超过 `limit` 就取消，撤销它的效应。旧的 v5 镜像不看时限。
    ///
    /// # Safety
    /// 同 [`Runtime::invoke_tool_v5`]。
    pub unsafe fn invoke_tool_within(
        &self,
        id: StrandId,
        name: &str,
        args: Vec<u8>,
        size: usize,
        limit: Option<Duration>,
    ) -> Result<ToolOutput, String> {
        if let Some((vm, queue)) = self.v6_tool(id)? {
            let &(entry, apply) = vm
                .spec
                .tools
                .get(name)
                .ok_or_else(|| format!("undeclared tool {name}"))?;
            let draft = (apply != 0).then(|| Draft {
                id,
                generation: queue.clone(),
                apply,
            });
            let output = ToolOutput {
                args,
                result: vec![0; size],
                _temp: Heap::new(vm.heap.live.clone()),
                _lease: None,
                draft,
            };
            return self.invoke_v6(vm, queue, entry, output, limit);
        }
        self.execute_with(id, |cx| {
            let vm = Vm::get(&self.inner, id)?;
            if vm.spec.info.abi_version != abi::VERSION {
                return Err("the tool was replaced".into());
            }
            let &(entry, apply) = vm
                .spec
                .tools
                .get(name)
                .ok_or_else(|| format!("undeclared tool {name}"))?;
            let mut result = vec![0u8; size];
            let mut call = Call::new(vm);
            let temp = call.temp.clone();
            let rc = call.invoke(
                entry,
                Args::Entry(
                    call.vm.state,
                    args.as_ptr() as usize,
                    result.as_mut_ptr() as usize,
                ),
            )?;
            if rc != 0 {
                return Err(format!("tool {name} returned {rc}"));
            }
            cx.effects.append(call.finish()?);
            let draft = (apply != 0).then(|| Draft {
                id,
                generation: self.st().strands[&id].calls.clone(),
                apply,
            });
            Ok(ToolOutput {
                args,
                result,
                _temp: temp,
                _lease: Some(self.st().strands[&id].lineage.lease.clone()),
                draft,
            })
        })
        .map_err(|e| format!("the tool queue is not available: {e:?}"))?
    }

    /// 同 [`Runtime::apply_v5`]，在异步代码里等它做完。只用于 v6。
    pub(super) async fn apply_v6(&self, mut output: ToolOutput) -> Result<(), String> {
        let d = output
            .draft
            .take()
            .ok_or("this is not a draft that can be submitted")?;
        let (vm, queue) = self.v6_tool(d.id)?.ok_or("submitting needs a v6 entry")?;
        if !Arc::ptr_eq(&queue, &d.generation) {
            return Err("the tool was replaced".into());
        }
        let this = vm.state;
        let job = self.start_entry(vm, queue, d.apply, this, output)?;
        job.await.map(drop)
    }

    /// 提交只能进入创建草稿的那一代。放弃时直接丢弃 ToolOutput 即可。
    pub fn apply_v5(&self, mut output: ToolOutput) -> Result<(), String> {
        let d = output
            .draft
            .take()
            .ok_or("this is not a draft that can be submitted")?;
        if let Some((vm, queue)) = self.v6_tool(d.id)? {
            if !Arc::ptr_eq(&queue, &d.generation) {
                return Err("the tool was replaced".into());
            }
            return self.invoke_v6(vm, queue, d.apply, output, None).map(drop);
        }
        self.execute_with(d.id, |cx| {
            if !Arc::ptr_eq(&self.st().strands[&d.id].calls, &d.generation) {
                return Err("the tool was replaced".into());
            }
            let mut call = Call::new(Vm::get(&self.inner, d.id)?);
            let rc = call.invoke(
                d.apply,
                Args::Entry(
                    call.vm.state,
                    output.args.as_ptr() as usize,
                    output.result.as_ptr() as usize,
                ),
            )?;
            if rc != 0 {
                return Err(format!("submitting returned {rc}"));
            }
            cx.effects.append(call.finish()?);
            Ok(())
        })
        .map_err(|e| format!("the draft is no longer valid: {e:?}"))?
    }
}
