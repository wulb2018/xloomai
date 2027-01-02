//! XIR 6.3。值的深拷贝由编译器生成，宿主只持有根槽和 out 调用的主人。
use super::codec::{roomy, Coder};
use super::*;
use std::ops::Range;
mod store;
pub(in crate::runtime) use store::{Saver, Store};

pub(super) struct Field {
    name: String,
    ty: String,
    shape: String,
    /// 存盘用的编码。有的类型只能交接，不能存盘。
    coder: Result<Arc<Coder>, String>,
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
        let (ty, shape) = value.split_once('\0').ok_or("the `keep` has no shape")?;
        let layout = x_xir::xtype::Layouts::new(types)
            .of_text(ty)
            .map_err(|_| format!("invalid type of keep {name}"))?;
        let end = row
            .a
            .checked_add(layout.size as usize)
            .ok_or("`keep` offset overflow")?;
        if row.flags != 0
            || shape.is_empty()
            || !row.a.is_multiple_of(layout.align as usize)
            || end > state_size
            || row.b >= state_size
        {
            return Err(format!("invalid layout of keep {name}"));
        }
        Ok(Self {
            name,
            ty: ty.into(),
            shape: shape.into(),
            coder: Coder::new(types, ty).map(Arc::new),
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
        self.migrations.get(shape).copied().ok_or_else(|| {
            format!(
                "the shape of keep {} changed and no `migrate` matches; it was {shape}, now it is {}",
                self.name, self.shape
            )
        })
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
            return Err(format!(
                "the entry, name or layout of keep {} conflicts",
                k.name
            ));
        }
    }
    for (name, shape, pc) in migrations {
        let k = m
            .keeps
            .iter_mut()
            .find(|k| k.name == name)
            .ok_or("the target of `migrate` does not exist")?;
        if !entry(pc) || k.shape == shape || k.migrations.insert(shape, pc).is_some() {
            return Err(format!("invalid source or entry of migrate {name}"));
        }
    }
    Ok(())
}

pub(in crate::runtime) fn check(old: &Strand, new: &Plan) -> Result<(), String> {
    // 停着的线交出去的是存着的那一份，它可能来自更早的版本。
    if let (Some(Ok(saved)), Some(new)) = (&*old.keeps.0.lock().unwrap(), &new.native) {
        return new.keeps.iter().try_for_each(|field| {
            let value = saved.values.get(&field.name);
            value.map_or(Ok(()), |v| field.receiver(&v.shape).map(drop))
        });
    }
    if let (Some(old), Some(new)) = (&old.plan.native, &new.native) {
        for field in &new.keeps {
            if let Some(prev) = old.keeps.iter().find(|k| k.name == field.name) {
                field.receiver(&prev.shape)?;
                if field.shape == prev.shape
                    && (field.range.len() != prev.range.len() || field.align != prev.align)
                {
                    return Err(format!(
                        "keep {} has the same shape but another layout",
                        field.name
                    ));
                }
            }
        }
    }
    Ok(())
}

struct Value {
    shape: String,
    ty: String,
    coder: Result<Arc<Coder>, String>,
    addr: usize,
    _owner: Arc<Heap>,
}
struct Snapshot {
    /// 值用到的类型。
    types: Arc<str>,
    values: BTreeMap<String, Value>,
}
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
        return Err("the `keep` entry did not end normally".into());
    }
    Ok(())
}

fn export(vm: &Vm) -> Result<Arc<Snapshot>, String> {
    let mut values = BTreeMap::new();
    for field in &vm.spec.keeps {
        let flag = guard::copy_in(vm.state + field.flag, 1).ok_or("cannot read the `keep` flag")?;
        if flag[0] == 0 {
            continue;
        }
        let heap = Heap::new(vm.heap.live.copies());
        let addr = heap.alloc(field.range.len(), field.align)?;
        invoke(vm, field.out, 0, addr, heap.clone())
            .map_err(|e| format!("cannot export keep {}: {e}", field.name))?;
        values.insert(
            field.name.clone(),
            Value {
                shape: field.shape.clone(),
                ty: field.ty.clone(),
                coder: field.coder.clone(),
                addr,
                _owner: heap,
            },
        );
    }
    let types = vm.spec.keep_types.clone();
    Ok(Arc::new(Snapshot { types, values }))
}

impl Runtime {
    /// 只在调用队列清空、逆操作结束后执行，且不持有状态锁。
    pub(in crate::runtime) fn save_keeps(&self, id: StrandId) {
        let (slot, store) = {
            let st = self.st();
            let f = &st.strands[&id];
            // 还没有提交的新版本可能退回，它的数据不存盘。
            let store = st.store.clone().filter(|_| f.lasting);
            if (f.retired && f.lib.is_some() && store.is_none())
                || f.faulted.is_some()
                || f.plan.native.as_ref().is_none_or(|m| m.keeps.is_empty())
            {
                return;
            }
            (f.keeps.clone(), store.map(|s| (s, f.name.clone())))
        };
        // 编排线程可能是主线程，栈比执行工具的线程小。工具存得进去的，这里也要取得出来。
        let snapshot = Vm::get(&self.inner, id).and_then(|vm| roomy(|| export(&vm)));
        match (&snapshot, store) {
            (Ok(snapshot), Some((store, name))) => store.put(&name, snapshot.clone()),
            (Ok(_), None) => {}
            (Err(e), _) => self.fail_host(id, e.clone()),
        }
        *slot.0.lock().unwrap() = Some(snapshot);
    }

    pub(in crate::runtime) fn restore_keeps(
        &self,
        id: StrandId,
        slot: Handoff,
    ) -> Result<(), String> {
        let saved = slot.0.lock().unwrap().take();
        let from_disk = saved.is_none();
        let snapshot = match saved {
            Some(saved) => saved?,
            None => match self.stored_keeps(id)? {
                Some(stored) => stored,
                None => return Ok(()),
            },
        };
        let import = |vm: &Vm| {
            for field in &vm.spec.keeps {
                let Some(value) = snapshot.values.get(&field.name) else {
                    continue;
                };
                let pc = field.receiver(&value.shape)?;
                invoke(vm, pc, value.addr, 0, Heap::new(vm.heap.live.clone()))
                    .map_err(|e| format!("cannot import keep {}: {e}", field.name))?;
            }
            Ok(())
        };
        let restored = Vm::get(&self.inner, id).and_then(|vm| roomy(|| import(&vm)));
        if restored.is_err() {
            // 没用上就还留着，换成能接的版本时再交接。
            *slot.0.lock().unwrap() = Some(Ok(snapshot));
        }
        restored.map_err(|e| match from_disk {
            true => {
                if let Some(f) = self.st().strands.get_mut(&id) {
                    f.misfit = true;
                }
                format!("the saved data does not fit: {e}")
            }
            false => e,
        })
    }

    /// 手上没有数据时用存过的：刚启动，或者上次断线了。
    fn stored_keeps(&self, id: StrandId) -> Result<Option<Arc<Snapshot>>, String> {
        let (store, name) = {
            let st = self.st();
            let Some(store) = st.store.clone() else {
                return Ok(None);
            };
            let name = st.name(id);
            let twin = |(other, f): (&StrandId, &Strand)| {
                *other != id && f.name == name && f.native.is_some()
            };
            if st.strands.iter().any(twin) {
                return Err(format!("more than one strand is named {name}, so their data cannot be saved separately"));
            }
            (store, name)
        };
        store.load(&name, &self.live_region_bytes)
    }
}
