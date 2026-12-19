//! 按 XIR 参数记录调用工具。草稿持有原参数及其临时主人，提交消耗它自身。
use super::*;

pub struct ToolOutput {
    args: Vec<u8>,
    result: Vec<u8>,
    _temp: Arc<Heap>,
    draft: Option<Draft>,
}

struct Draft {
    id: StrandId,
    generation: Arc<CallQueue>,
    apply: usize,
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
    /// 调用 v5 普通工具或产生草稿。参数及返回槽布局由 image_info 的工具签名和类型表决定。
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
        self.execute_with(id, |cx| {
            let vm = Vm::get(&self.inner, id)?;
            let &(entry, apply) = vm
                .spec
                .tools
                .get(name)
                .ok_or_else(|| format!("未声明的工具 {name}"))?;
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
                return Err(format!("工具 {name} 返回 {rc}"));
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
                draft,
            })
        })
        .map_err(|e| format!("工具队列不可用 {e:?}"))?
    }

    /// 提交只能进入创建草稿的那一代。放弃时直接丢弃 ToolOutput 即可。
    pub fn apply_v5(&self, mut output: ToolOutput) -> Result<(), String> {
        let d = output.draft.take().ok_or("这不是可提交的草稿")?;
        self.execute_with(d.id, |cx| {
            if !Arc::ptr_eq(&self.st().strands[&d.id].calls, &d.generation) {
                return Err("工具已换代".into());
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
                return Err(format!("提交返回 {rc}"));
            }
            cx.effects.append(call.finish()?);
            Ok(())
        })
        .map_err(|e| format!("草稿已失效 {e:?}"))?
    }
}
