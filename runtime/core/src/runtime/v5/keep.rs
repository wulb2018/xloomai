//! XIR 6.3。值的深拷贝由编译器生成，宿主只持有根槽和 out 调用的主人。
use super::*;
use std::ops::Range;

pub(super) struct Field {
    name: String,
    shape: String,
    range: Range<usize>,
    align: usize,
    flag: usize,
    out: usize,
    input: usize,
    migrations: HashMap<String, usize>,
}

impl Field {
    pub(super) fn parse(
        name: String,
        value: &str,
        row: &abi::Row,
        types: &[x_xir::TypeDecl],
        state_size: usize,
    ) -> Result<Self, String> {
        let (ty, shape) = value.split_once('\0').ok_or("keep 缺少结构")?;
        let layout = x_xir::xtype::Layouts::new(types)
            .of_text(ty)
            .map_err(|_| format!("keep {name} 类型无效"))?;
        let end = row
            .a
            .checked_add(layout.size as usize)
            .ok_or("keep 偏移溢出")?;
        if row.flags != 0
            || shape.is_empty()
            || !row.a.is_multiple_of(layout.align as usize)
            || end > state_size
            || row.b >= state_size
        {
            return Err(format!("keep {name} 的布局无效"));
        }
        Ok(Self {
            name,
            shape: shape.into(),
            range: row.a..end,
            align: layout.align as usize,
            flag: row.b,
            out: row.entry,
            input: row.apply,
            migrations: HashMap::new(),
        })
    }
    fn receiver(&self, shape: &str) -> Result<usize, String> {
        if self.shape == shape {
            return Ok(self.input);
        }
        self.migrations
            .get(shape)
            .copied()
            .ok_or_else(|| format!("keep {} 的结构已改变，缺少匹配的 migrate", self.name))
    }
}

pub(super) fn validate(
    m: &mut Metadata,
    migrations: Vec<(String, String, usize)>,
) -> Result<(), String> {
    let entry = |pc| matches!(m.functions.get(&pc), Some(&(v6::ENTRY, 0, 0)));
    for (i, k) in m.keeps.iter().enumerate() {
        if !entry(k.out)
            || !entry(k.input)
            || k.range.contains(&k.flag)
            || m.keeps[..i].iter().any(|p| {
                p.name == k.name
                    || p.flag == k.flag
                    || p.range.contains(&k.flag)
                    || k.range.contains(&p.flag)
                    || (p.range.start.max(k.range.start) < p.range.end.min(k.range.end))
            })
        {
            return Err(format!("keep {} 的入口、名字或布局冲突", k.name));
        }
    }
    for (name, shape, pc) in migrations {
        let k = m
            .keeps
            .iter_mut()
            .find(|k| k.name == name)
            .ok_or("migrate 目标不存在")?;
        if !entry(pc) || k.shape == shape || k.migrations.insert(shape, pc).is_some() {
            return Err(format!("migrate {name} 的来源或入口无效"));
        }
    }
    Ok(())
}

pub(in crate::runtime) fn check(old: &Plan, new: &Plan) -> Result<(), String> {
    if let (Some(old), Some(new)) = (&old.native, &new.native) {
        for field in &new.keeps {
            if let Some(prev) = old.keeps.iter().find(|k| k.name == field.name) {
                field.receiver(&prev.shape)?;
                if field.shape == prev.shape
                    && (field.range.len() != prev.range.len() || field.align != prev.align)
                {
                    return Err(format!("keep {} 的同结构布局不符", field.name));
                }
            }
        }
    }
    Ok(())
}

struct Value {
    shape: String,
    addr: usize,
    _owner: Arc<Heap>,
}
type Snapshot = HashMap<String, Value>;
type Saved = Option<Result<Arc<Snapshot>, String>>;

/// 老实例和回滚镜像共用一个存放处。新实例只取不可变快照，不能覆盖回滚数据。
#[derive(Default, Clone)]
pub(in crate::runtime) struct Handoff(Arc<Mutex<Saved>>);
impl Handoff {
    pub(in crate::runtime) fn fork(&self) -> Self {
        Self(Arc::new(Mutex::new(self.0.lock().unwrap().clone())))
    }
    pub(in crate::runtime) fn check(&self) -> Result<(), String> {
        match &*self.0.lock().unwrap() {
            Some(Err(e)) => Err(e.clone()),
            _ => Ok(()),
        }
    }
}

fn invoke(vm: &Vm, pc: usize, arg: usize, ret: usize, heap: Arc<Heap>) -> Result<(), String> {
    let mut call = Call::new(vm.clone());
    call.temp = heap;
    call.transferring = true;
    let rc = call.invoke(pc, Args::Entry(vm.state, arg, ret))?;
    if rc != 0 || call.waiting.is_some() || !call.finish()?.is_empty() {
        return Err("keep 入口未正常结束".into());
    }
    Ok(())
}

fn export(vm: &Vm) -> Result<Arc<Snapshot>, String> {
    let mut values = HashMap::new();
    for field in &vm.spec.keeps {
        let flag = guard::copy_in(vm.state + field.flag, 1).ok_or("无法读取 keep 标志")?;
        if flag[0] == 0 {
            continue;
        }
        let heap = Heap::new(vm.heap.live.clone());
        let addr = heap.alloc(field.range.len(), field.align)?;
        invoke(vm, field.out, 0, addr, heap.clone())
            .map_err(|e| format!("导出 keep {} 失败，{e}", field.name))?;
        values.insert(
            field.name.clone(),
            Value {
                shape: field.shape.clone(),
                addr,
                _owner: heap,
            },
        );
    }
    Ok(Arc::new(values))
}

impl Runtime {
    /// 只在调用队列清空、逆操作结束后执行，且不持有状态锁。
    pub(in crate::runtime) fn save_keeps(&self, id: StrandId) {
        let slot = {
            let st = self.st();
            let f = &st.strands[&id];
            if (f.retired && f.lib.is_some())
                || f.faulted.is_some()
                || f.plan.native.as_ref().is_none_or(|m| m.keeps.is_empty())
            {
                return;
            }
            f.keeps.clone()
        };
        let snapshot = Vm::get(&self.inner, id).and_then(|vm| export(&vm));
        if let Err(e) = &snapshot {
            self.fail_host(id, e.clone())
        }
        *slot.0.lock().unwrap() = Some(snapshot);
    }

    pub(in crate::runtime) fn restore_keeps(
        &self,
        id: StrandId,
        slot: Handoff,
    ) -> Result<(), String> {
        let Some(values) = slot.0.lock().unwrap().take() else {
            return Ok(());
        };
        let values = values?;
        let vm = Vm::get(&self.inner, id)?;
        for field in &vm.spec.keeps {
            let Some(value) = values.get(&field.name) else {
                continue;
            };
            let pc = field.receiver(&value.shape)?;
            invoke(&vm, pc, value.addr, 0, Heap::new(vm.heap.live.clone()))
                .map_err(|e| format!("导入 keep {} 失败，{e}", field.name))?;
        }
        Ok(())
    }
}
