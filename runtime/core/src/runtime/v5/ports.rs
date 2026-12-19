//! 接口槽号与成员号不同。提供时复制并检查函数表，使用时先取得同一代的调用权。
use super::*;

impl Call<'_> {
    pub(super) fn provide(&mut self, index: usize, ptr: usize) -> Result<(), String> {
        let mut st = self.vm.st();
        let f = st.strands.get_mut(&self.vm.id).unwrap();
        let give = f.gives.get(index).ok_or("提供端口序号无效")?;
        if f.state != State::Loading || f.table.contains_key(&give.key) {
            return Err("非织入期或重复提供".into());
        }
        let words = guard::copy_in(ptr, give.iface.fields.len() * 8).ok_or("接口表无法读取")?;
        let entries: Vec<usize> = words
            .chunks_exact(8)
            .map(|b| usize::from_le_bytes(b.try_into().unwrap()))
            .collect();
        if entries.is_empty()
            || entries
                .iter()
                .skip(1)
                .any(|&pc| !f.lib.as_ref().is_some_and(|l| l.owns_code(pc)))
        {
            return Err("接口表含有无效的函数地址".into());
        }
        let key = give.key.clone();
        f.native
            .as_mut()
            .unwrap()
            .ports
            .insert(key.clone(), entries);
        f.table.insert(key.clone(), ptr as *const c_void);
        f.acc.push(Inverse::Withdraw(key));
        Ok(())
    }

    pub(super) fn cross(
        &mut self,
        port: usize,
        member: usize,
        args: usize,
        ret: usize,
        act: bool,
    ) -> Result<u64, String> {
        let key = self.vm.spec.needs.get(port).ok_or("依赖序号无效")?;
        let (id, caller, queue, this, entry, back) = {
            let st = self.vm.st();
            let f = &st.strands[&self.vm.id];
            let iface = &f
                .needs
                .iter()
                .find(|n| n.key == *key)
                .ok_or("非接口依赖")?
                .iface;
            let (slot, field) = iface
                .fields
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(_, f)| !f.ty.starts_with("backward("))
                .nth(member)
                .ok_or("接口成员序号无效")?;
            if act != field.ty.starts_with("act(")
                || act
                    && !self
                        .vm
                        .spec
                        .acts
                        .contains(&(key.clone(), field.name.clone()))
            {
                return Err("未声明的 act 或错误的调用种类".into());
            }
            let bound = f
                .committed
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
                });
            let Some(id) = bound else { return Ok(1) };
            let provider = &st.strands[&id];
            if provider.faulted.is_some() {
                return Ok(1);
            }
            let Some(table) = provider.native.as_ref().and_then(|v| v.ports.get(key)) else {
                return Ok(1);
            };
            let back = if act {
                Some(*table.get(slot + 1).ok_or("缺少 backward")?)
            } else {
                None
            };
            (
                id,
                f.calls.clone(),
                provider.calls.clone(),
                table[0],
                *table.get(slot).ok_or("缺少入口")?,
                back,
            )
        };
        let Ok(_turn) = (if self.undo {
            queue.enter_cleanup()
        } else {
            queue.enter_from(&caller, self.branch)
        }) else {
            return Ok(1);
        };
        let vm = Vm::get(&self.vm.inner, id)?;
        let mut sub = self.child(vm.clone());
        if act {
            sub.temp = self.vm.heap.clone()
        }
        if !matches!(sub.invoke(entry, Args::Entry(this, args, ret)), Ok(0)) {
            return Ok(1);
        }
        let mut effects = sub.finish()?;
        if let Some(pc) = back {
            let weak = Arc::downgrade(&self.vm.inner);
            let caller_id = self.vm.id;
            let generation = queue.clone();
            effects.record(move || {
                let Some(inner) = weak.upgrade() else { return };
                let run = || -> Result<(), String> {
                    let _turn = generation.enter_cleanup().map_err(|_| "提供方已停用")?;
                    {
                        let st = Locked::new(&inner);
                        let f = st.strands.get(&id).ok_or("提供方已拆出")?;
                        if !Arc::ptr_eq(&f.calls, &generation) || f.faulted.is_some() {
                            return Err("提供方已换代或断线".into());
                        }
                    }
                    let mut undo = Call::new(Vm::get(&inner, id)?);
                    undo.undo = true;
                    if undo.invoke(pc, Args::Entry(this, args, ret))? != 0 {
                        return Err("backward 返回非零".into());
                    }
                    Ok(())
                };
                if let Err(e) = run() {
                    if let Ok(caller) = Vm::get(&inner, caller_id) {
                        caller.log(format!("backward 未完成 {e}"))
                    }
                }
            });
        }
        self.journal.effects.append(effects);
        self.publish_branch();
        Ok(0)
    }
}
