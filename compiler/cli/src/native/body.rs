//! 每个资源只允许一个拥有者。借用、锁和未结束的线程以局部名字指向所有者。
//! 工作函数只能调用更早声明的工作函数，因而不可能形成循环等待。
use super::*;

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Word,
    Vector,
    Buffer(u64),
    Slice(String, bool),
    Task(Option<String>),
    Atomic,
    Mutex,
    Guard(String),
    Tls,
}
use Kind::*;
impl Kind {
    fn cleanup(&self) -> Option<&'static str> {
        Some(match self {
            Word | Vector => return None,
            Slice(..) => "release",
            Guard(_) => "unlock",
            Task(_) => "join_discard",
            _ => "drop",
        })
    }
}

#[derive(Default)]
struct State {
    shared: Option<String>,
    live: BTreeMap<String, Kind>,
    declared: BTreeSet<String>,
    order: Vec<String>,
    ops: Vec<Value>,
}
impl State {
    fn bind(&mut self, id: &Ident, k: Kind) -> Checked<()> {
        if !self.declared.insert(id.name.clone()) {
            return Err((id.pos, "a local name cannot be repeated or used again".into()));
        }
        self.order.push(id.name.clone());
        self.live.insert(id.name.clone(), k);
        Ok(())
    }
    fn locked(&self) -> bool {
        self.live.values().any(|k| matches!(k, Guard(_)))
    }
    fn borrowed(&self, id: &str, exclusive: bool) -> bool {
        self.live
            .values()
            .any(|k| matches!(k, Slice(base, write) if base == id && (exclusive || *write)))
    }
    fn cleanup(&mut self, line: u32) {
        for id in self.order.iter().rev() {
            let Some(k) = self.live.remove(id) else {
                continue;
            };
            if self.shared.as_ref() == Some(id) {
                continue;
            }
            let Some(op) = k.cleanup() else { continue };
            self.ops
                .push(json!({"op":op,"args":[id],"line":line,"implicit":true}));
        }
    }
}
pub(super) fn check(
    f: &FnDecl,
    layouts: &BTreeMap<String, Layout>,
    workers: &BTreeMap<String, Option<&str>>,
    shared: Option<&str>,
    target: Profile,
) -> Checked<Vec<Value>> {
    let mut state = State::default();
    for (i, p) in f.sig.params.iter().enumerate() {
        let kind = match (i, shared) {
            (1, Some(ty)) => {
                state.shared = Some(p.name.name.clone());
                if ty == "SharedAtomic" {
                    Atomic
                } else {
                    Mutex
                }
            }
            _ => Word,
        };
        state.bind(&p.name, kind)?
    }
    for (index, stmt) in f.body.stmts.iter().enumerate() {
        let err = |s: &str| (stmt.pos, s.to_owned());
        if stmt.resource {
            return Err(err("a native target frees things by ownership and does not use strand resources"));
        }
        let (out, expr, ret) = match &stmt.kind {
            StmtKind::Const(d) if d.ty.is_none() && d.else_.is_none() => {
                (Some(&d.name), &d.value, false)
            }
            StmtKind::Expr { expr, undo: None } => (None, expr, false),
            StmtKind::Return(Some(expr)) if index + 1 == f.body.stmts.len() => (None, expr, true),
            StmtKind::Wait(_) => return Err(err("a native target does not allow strands to wait, and a lock cannot be held across a wait")),
            _ => return Err(err("only const statements in sequence, operations and a return at the end are allowed")),
        };
        let (op, args) = match &expr.kind {
            ExprKind::Call { callee, args } => {
                let ExprKind::Name(op) = &callee.kind else {
                    return Err(err("expected a named system operation"));
                };
                (op.as_str(), arguments(op, args, expr.pos)?)
            }
            _ => ("copy", vec![atom(expr)?]),
        };
        if !target.allows(op, &args) {
            return Err(err("a target without a host does not allow this operation or an allocator"));
        }
        let kind = state
            .apply(op, &args, layouts, workers)
            .map_err(|s| err(&s))?;
        let cleanup = kind.as_ref().and_then(Kind::cleanup);
        if ret {
            if kind != Some(Word) {
                return Err(err("the return value must be I64; borrows and resources cannot leave the function"));
            }
        } else {
            match (out, kind) {
                (Some(id), Some(k)) => state.bind(id, k)?,
                (None, None) => {}
                _ => return Err(err("the result of an operation must go into a const, and an operation without a value cannot be bound")),
            }
        }
        let line = stmt.pos.line;
        state
            .ops
            .push(json!({"line":line,"op":op,"args":args,"out":out.map(|n|&n.name),"result":ret,"cleanup":cleanup}));
        if ret {
            state.cleanup(line);
            return Ok(state.ops);
        }
    }
    Err((f.body.pos, "the function has no return at the end".into()))
}
fn atom(expr: &Expr) -> Checked<String> {
    match &expr.kind {
        ExprKind::Name(s) => Ok(s.clone()),
        ExprKind::Int(s) if s.bytes().all(|b| b.is_ascii_digit()) => s
            .parse::<i64>()
            .map(|n| n.to_string())
            .map_err(|_| (expr.pos, "it does not fit in I64".into())),
        _ => Err((
            expr.pos,
            "an argument must be a name or a non-negative decimal I64; bind a nested operation to a name first".into(),
        )),
    }
}
fn arguments(op: &str, args: &[Arg], pos: Pos) -> Checked<Vec<String>> {
    let labels: &[&str] = match op {
        "allocate" => &["allocator", "bytes", "align"],
        "load" => &["slice", "offset"],
        "store" => &["slice", "offset", "value"],
        "atomic_load" => &["cell", "order"],
        "atomic_store" | "atomic_add" => &["cell", "value", "order"],
        "locked_store" => &["guard", "value"],
        "tls_store" => &["slot", "value"],
        "spawn_shared" => &["task", "value", "shared"],
        "spawn" => &["task", "value"],
        "lane" => &["vector", "index"],
        "add" | "sub" | "mul" | "vector_add" => &["left", "right"],
        "borrow" | "borrow_mut" | "transfer" | "drop" => &["owner"],
        "release" => &["slice"],
        "join" => &["task"],
        "lock" => &["mutex"],
        "unlock" | "locked_load" => &["guard"],
        "tls_load" => &["slot"],
        "machine" => &["instruction"],
        "size_of" | "align_of" => &["type_name"],
        "copy" | "atomic_new" | "mutex_new" | "tls_new" | "splat" => &["value"],
        _ => return Err((pos, format!("unknown system operation {op}"))),
    };
    if args.len() != labels.len() {
        return Err((pos, format!("{op} needs the arguments {}", labels.join(", "))));
    }
    labels
        .iter()
        .map(|label| {
            let a = args
                .iter()
                .find(|a| {
                    a.name
                        .as_ref()
                        .map_or(args.len() == 1, |n| n.name == *label)
                })
                .ok_or((pos, format!("argument {label} is missing")))?;
            atom(&a.value)
        })
        .collect()
}
impl State {
    // arguments 已将实参按签名重排，操作的元数由同一入口检查。
    fn apply(
        &mut self,
        op: &str,
        a: &[String],
        layouts: &BTreeMap<String, Layout>,
        workers: &BTreeMap<String, Option<&str>>,
    ) -> Result<Option<Kind>, String> {
        let x = &a[0];
        let first = self.live.get(x);
        let word = |v: &str| v.parse::<i64>().is_ok() || self.live.get(v) == Some(&Word);
        let order = |s: &str| matches!(s, "relaxed" | "seq_cst");
        if self.locked()
            && matches!(
                op,
                "allocate" | "drop" | "mutex_new" | "atomic_new" | "tls_new"
            )
        {
            return Err("an outer resource cannot be created or freed while a lock is held".into());
        }
        let value = match op {
            "transfer" if matches!(first, Some(Buffer(_))) && !self.borrowed(x, true) => {
                self.live.remove(x).expect("an owner that was checked")
            }
            "copy" if word(x) => Word,
            "add" | "sub" | "mul" if word(x) && word(&a[1]) => Word,
            "size_of" | "align_of" if layouts.contains_key(x) => Word,
            "allocate" => {
                let n = a[1].parse::<u64>().unwrap_or(0);
                let align = a[2].parse::<u64>().unwrap_or(0);
                if !matches!(x.as_str(), "system_heap" | "caller_heap")
                    || !(8..=67108864).contains(&n)
                    || !(8..=4096).contains(&align)
                    || !align.is_power_of_two()
                {
                    return Err("the allocator, number of bytes or alignment is invalid".into());
                }
                Buffer(n)
            }
            "borrow" | "borrow_mut" if matches!(first, Some(Buffer(_))) => {
                let write = op == "borrow_mut";
                if self.borrowed(x, write) {
                    return Err("a writable borrow must be the only one".into());
                }
                Slice(x.clone(), write)
            }
            "load" | "store" => {
                let Some(Slice(base, write)) = first else {
                    return Err("expected a valid borrow".into());
                };
                let Some(Buffer(n)) = self.live.get(base) else {
                    return Err("the owner is no longer valid".into());
                };
                let offset = a[1].parse::<u64>().map_err(|_| "the offset must be a constant")?;
                if offset % 8 != 0 || offset > n - 8 {
                    return Err("the I64 offset is not aligned or out of range".into());
                }
                if op == "store" {
                    if !write || !word(&a[2]) {
                        return Err("writing needs an exclusive borrow and an I64".into());
                    }
                    return Ok(None);
                }
                Word
            }
            "spawn" if workers.get(x) == Some(&None) && word(&a[1]) && !self.locked() => Task(None),
            "spawn_shared" if word(&a[1]) && !self.locked() => {
                if !matches!(
                    (workers.get(x), self.live.get(&a[2])),
                    (Some(Some("SharedAtomic")), Some(Atomic))
                        | (Some(Some("SharedMutex")), Some(Mutex))
                ) {
                    return Err("the worker function and the shared object have different types".into());
                }
                Task(Some(a[2].clone()))
            }
            "join" if matches!(first, Some(Task(_))) && !self.locked() => {
                self.live.remove(x);
                Word
            }
            "join" | "spawn" | "spawn_shared" if self.locked() => {
                return Err("a thread cannot be started or waited for while a lock is held".into())
            }
            "mutex_new" if word(x) => Mutex,
            "lock" if first == Some(&Mutex) && !self.locked() => Guard(x.clone()),
            "locked_load" if matches!(first, Some(Guard(_))) => Word,
            "locked_store" if matches!(first, Some(Guard(_))) && word(&a[1]) => return Ok(None),
            "tls_new" if word(x) => Tls,
            "tls_load" if first == Some(&Tls) => Word,
            "tls_store" if first == Some(&Tls) && word(&a[1]) => return Ok(None),
            "atomic_new" if word(x) => Atomic,
            "atomic_load" if first == Some(&Atomic) && (order(&a[1]) || a[1] == "acquire") => Word,
            "atomic_store"
                if first == Some(&Atomic)
                    && word(&a[1])
                    && (order(&a[2]) || a[2] == "release_order") =>
            {
                return Ok(None)
            }
            "atomic_add"
                if first == Some(&Atomic)
                    && word(&a[1])
                    && (order(&a[2])
                        || matches!(a[2].as_str(), "acquire" | "release_order" | "acq_rel")) =>
            {
                Word
            }
            "splat" if word(x) => Vector,
            "vector_add" if first == Some(&Vector) && self.live.get(&a[1]) == Some(&Vector) => {
                Vector
            }
            "lane" if first == Some(&Vector) && matches!(a[1].as_str(), "0" | "1") => Word,
            "machine" if matches!(x.as_str(), "pause" | "lfence") => return Ok(None),
            "drop" | "unlock" | "release" => {
                if self.shared.as_ref() == Some(x)
                    || self
                        .live
                        .values()
                        .any(|k| matches!(k,Task(Some(base)) if base==x))
                {
                    return Err("a synchronization object borrowed by a worker thread cannot be destroyed".into());
                }
                match (op, first) {
                    ("drop", Some(Buffer(_))) if !self.borrowed(x, true) => {}
                    ("drop", Some(Atomic | Tls))
                    | ("unlock", Some(Guard(_)))
                    | ("release", Some(Slice(..))) => {}
                    ("drop", Some(Mutex))
                        if !self.live.values().any(|v| matches!(v,Guard(m) if m==x)) => {}
                    _ => return Err("the object is still in use, no longer valid, or freed in the wrong way".into()),
                }
                self.live.remove(x);
                return Ok(None);
            }
            _ => return Err(format!("the type, lifetime or options of {op} are not valid")),
        };
        Ok(Some(value))
    }
}
