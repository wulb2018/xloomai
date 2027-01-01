//! 看 `act` 撤销得对不对（xir.md 14.5）。只记下字段的值和有没有同时做过几次，比较由 `x test` 做。
use super::super::codec::roomy;
use super::*;
use crate::plan::Hook;

/// 一根线各个字段的值：名字和 JSON。不能编码的不在里面。
pub type Values = Vec<(String, String)>;

struct Field {
    name: String,
    ty: String,
    range: std::ops::Range<usize>,
}

/// 镜像里有字段表的线各有一份，重新激活时接着用。
pub(in crate::runtime::v5) struct Watch {
    fields: Vec<Field>,
    types: Vec<TypeDecl>,
    called: AtomicBool,
    /// 写了 `commutes`、做过还没有撤销的有几次。
    live: AtomicUsize,
    /// 曾经同时有两次以上。
    swap: AtomicBool,
    start: Mutex<Option<Values>>,
    end: Mutex<Option<Values>>,
}

impl Watch {
    /// `rows`：每个字段的名字、类型和在状态区里的偏移。
    pub(in crate::runtime::v5) fn new(
        rows: Vec<(String, String, usize)>,
        types: &str,
        state_size: usize,
    ) -> Result<Self, String> {
        let (unit, diags) = x_xir::check(types);
        if !diags.is_empty() {
            return Err("invalid type table used by the field table".into());
        }
        let mut layouts = Layouts::new(&unit.types);
        let mut fields: Vec<Field> = Vec::new();
        for (name, ty, at) in rows {
            let layout = layouts
                .of_text(&ty)
                .map_err(|_| format!("invalid type of field {name}"))?;
            let end = at.checked_add(layout.size as usize);
            let Some(end) = end.filter(|&end| end <= state_size) else {
                return Err(format!("field {name} is outside the state"));
            };
            if !at.is_multiple_of(layout.align as usize) || fields.iter().any(|f| f.name == name) {
                return Err(format!("field {name} is misaligned or duplicated"));
            }
            fields.push(Field {
                name,
                ty,
                range: at..end,
            });
        }
        drop(layouts);
        Ok(Self {
            fields,
            types: unit.types,
            called: AtomicBool::new(false),
            live: AtomicUsize::new(0),
            swap: AtomicBool::new(false),
            start: Mutex::default(),
            end: Mutex::default(),
        })
    }

    /// 做了一次 `act`。结果和撤销放在一起，撤销以后丢掉。
    pub(in crate::runtime::v5) fn did(self: &Arc<Self>, commutes: bool) -> Did {
        self.called.store(true, Ordering::Relaxed);
        if commutes && self.live.fetch_add(1, Ordering::Relaxed) > 0 {
            self.swap.store(true, Ordering::Relaxed);
        }
        Did(commutes.then(|| self.clone()))
    }

    pub(super) fn swapped(&self) -> bool {
        self.swap.load(Ordering::Relaxed)
    }

    /// 做过 `act` 的线，织入体执行完时和拆出之前的值。
    pub(super) fn report(&self) -> Option<(Values, Values)> {
        if !self.called.load(Ordering::Relaxed) {
            return None;
        }
        Some((
            self.start.lock().unwrap().take()?,
            self.end.lock().unwrap().take()?,
        ))
    }

    /// 织入体执行完时调用。这时登记的逆操作，拆出时在用到它的线都拆出以后、撤销织入体自己做的事以前执行。
    pub(super) fn hook(self: Arc<Self>, run: &Arc<Session>) -> Hook {
        let run = Arc::downgrade(run);
        Arc::new(move |cx| {
            let id = cx.id;
            *self.start.lock().unwrap() = self.read(&run, id);
            let (watch, run) = (self.clone(), run.clone());
            cx.effects.record(move || {
                let end = watch.read(&run, id);
                *watch.end.lock().unwrap() = end;
            });
            Ok(())
        })
    }

    fn read(&self, run: &std::sync::Weak<Session>, id: StrandId) -> Option<Values> {
        let run = run.upgrade()?;
        let state = Vm::get(&run.world.inner, id).ok()?.state;
        let show = |f: &Field| {
            let data = Some(f.range.len())
                .filter(|&n| n <= MOST)
                .and_then(|n| guard::copy_in(state + f.range.start, n))?;
            let text = run.codec.show(&self.types, &f.ty, &data).ok()?;
            Some((f.name.clone(), text))
        };
        roomy(|| Ok(self.fields.iter().filter_map(show).collect())).ok()
    }
}

/// 一次还没有撤销的 `act`。没写 `commutes` 的不用数。
pub(in crate::runtime::v5) struct Did(Option<Arc<Watch>>);
impl Drop for Did {
    fn drop(&mut self) {
        if let Some(watch) = &self.0 {
            watch.live.fetch_sub(1, Ordering::Relaxed);
        }
    }
}
