//! T4 单个测试世界。测试入口单独装载，目标线与它共享虚拟时钟，不共享装配锁。
use super::*;
use std::path::{Path, PathBuf};
use x_xir::{
    xtype::{self, Layouts},
    MemberKind, TestTarget, TypeDecl, Unit,
};
mod watch;
pub(super) use watch::{Did, Watch};

/// 一个值最多多少字节，超过的不编码、不传。
const MOST: usize = 64 << 20;

pub trait TestCodec: Send + Sync {
    fn show(&self, types: &[TypeDecl], ty: &str, data: &[u8]) -> Result<String, String>;
    fn validate(&self, rt: &Runtime, id: StrandId, name: &str, data: &[u8]) -> Result<(), String>;
    fn json(&self, rt: &Runtime, id: StrandId, name: &str, args: &str) -> (u64, String);
}

#[derive(Default)]
pub struct TestReport {
    pub reason: Option<&'static str>,
    pub message: String,
    pub expect: Option<u64>,
    /// 每个元素是一个 JSON 值的编码。
    pub values: Vec<String>,
    pub logs: Vec<String>,
    /// 通过时才有：做过的 `act` 撤销以后各个字段的值。
    pub acts: Vec<ActReport>,
    /// 一根线写了 `commutes` 的 `act` 曾经同时有两次以上还没有撤销，换一种次序撤销才有意义。
    pub swap: bool,
}
/// 一根线的字段，名字和 JSON。
pub struct ActReport {
    pub strand: String,
    /// 织入体执行完时。
    pub start: watch::Values,
    /// 拆出之前。
    pub end: watch::Values,
}
pub(in crate::runtime) struct Session {
    world: Runtime,
    images: PathBuf,
    pub(super) number: usize,
    codec: Box<dyn TestCodec>,
    report: Mutex<TestReport>,
    handles: Mutex<BTreeMap<StrandId, usize>>,
    undo: Mutex<Vec<Undo>>,
    /// 先做的先撤、先织入的先拆（`--undo first`）。
    first: bool,
    /// 织入过的线，按先后。
    watches: Mutex<Vec<(String, Arc<Watch>)>>,
    /// 测试拿到的草稿和出草稿的线。提交过的不在里面，线拆出以后是空的。
    drafts: Mutex<HashMap<u64, (StrandId, Option<StoredDraft>)>>,
}
struct Undo {
    id: StrandId,
    this: usize,
    pc: usize,
    queue: Arc<CallQueue>,
    out: ToolOutput,
    commutes: bool,
    _did: Option<Did>,
}
pub(super) struct Program {
    pub(super) pc: usize,
    pub(super) run: Arc<Session>,
    pub(super) unit: Unit,
}

// 子进程的真实时间上限由 x test 控制，这里只推进虚拟队列。
fn settle_virtual(root: &Runtime, world: &Runtime) -> bool {
    loop {
        // 测试里的 wait 唤醒目标线以后，也要收尾它的 during、进入后续条件块。
        world.settle();
        root.settle();
        if !root.has_pending() {
            return true;
        }
        if !root.clock.tick() {
            return false;
        }
    }
}

// testing.md 3.1：织入体（包括依赖刚到的旧线）可以拨钟。之后仍要跑完
// 当前可做的事，包括 during 等待的跨线调用，但不能替测试等待下一个定时器。
fn settle_weave(rt: &Runtime) -> bool {
    loop {
        rt.settle();
        if !rt.has_pending() {
            return true;
        }
        let loading = rt.st().strands.values().any(|f| f.state == State::Loading);
        if loading {
            if !rt.clock.tick() {
                return false;
            }
        } else if !rt.clock.tick_ready() {
            return rt.clock.has_timer();
        }
    }
}
impl Runtime {
    /// 一次执行单个受信任的测试镜像，真实超时由父进程负责。
    pub fn run_unit_test(
        image: &Path,
        images: &Path,
        number: usize,
        first: bool,
        codec: Box<dyn TestCodec>,
    ) -> Result<TestReport, String> {
        let clock = scheduler::Clock::virtual_time();
        let run = Arc::new(Session {
            world: Self::with_clock(LoaderKind::Mapped, clock.clone(), None)?,
            images: images.into(),
            number,
            codec,
            report: Default::default(),
            handles: Default::default(),
            undo: Default::default(),
            first,
            watches: Default::default(),
            drafts: Default::default(),
        });
        let root = Self::with_clock(LoaderKind::Mapped, clock, Some(run.clone()))?;
        let id = root.weave(image)?;
        let finished = settle_virtual(&root, &run.world);
        let ok = finished && root.state(id) == Some(State::Active);
        run.events(&root);
        if !ok {
            run.fail("fail", "测试取消或无法继续".into())
        }
        if let Err(e) = run.reverse(None) {
            run.fail("fail", e)
        }
        while let Some(id) = run.next_out() {
            if let Err(e) = run.remove(id) {
                run.fail("fail", e)
            }
        }
        run.world.unweave_all();
        root.unweave_all();
        for w in [&run.world, &root] {
            run.events(w);
            if w.live_region_bytes() != 0 || w.strand_count() != 0 {
                run.fail(
                    "leak",
                    format!(
                        "残留 {} 根线，{} 字节",
                        w.strand_count(),
                        w.live_region_bytes()
                    ),
                );
            }
        }
        let mut report = std::mem::take(&mut *run.report.lock().unwrap());
        if report.reason.is_none() {
            let watches = std::mem::take(&mut *run.watches.lock().unwrap());
            report.swap = watches.iter().any(|(_, w)| w.swapped());
            let act = |(strand, w): (String, Arc<Watch>)| {
                let (start, end) = w.report()?;
                Some(ActReport { strand, start, end })
            };
            report.acts = watches.into_iter().filter_map(act).collect();
        }
        Ok(report)
    }
}

impl Session {
    pub(super) fn log(&self, msg: String) {
        self.events(&self.world);
        self.report.lock().unwrap().logs.push(msg)
    }
    fn fail(&self, reason: &'static str, message: String) {
        let mut report = self.report.lock().unwrap();
        if report.reason.is_none() {
            report.reason = Some(if message.contains("offline：") {
                "offline"
            } else {
                reason
            });
            report.message = message;
        }
    }
    fn events(&self, w: &Runtime) {
        for e in w.take_events() {
            match e {
                Event::Log { msg, .. } => self.report.lock().unwrap().logs.push(msg),
                Event::Fault { name, detail, .. } => {
                    self.fail("fail", format!("{name} 断线，{detail}"))
                }
                Event::Failed { name, code, .. } => {
                    self.fail("fail", format!("{name} 执行失败，返回 {code}"))
                }
                Event::Removed {
                    name,
                    unmapped: Some(false),
                    ..
                } => self.fail("leak", format!("{name} 未解除映射")),
                _ => {}
            }
        }
    }
    /// 收尾时下一根要拆的线：平时是最后织入的，换次序时是没有别的线依赖的里面最先织入的。
    fn next_out(&self) -> Option<StrandId> {
        let handles = self.handles.lock().unwrap();
        if !self.first {
            return handles.keys().next_back().copied();
        }
        let st = self.world.st();
        let free = handles.keys().find(|&&id| !st.relied(id));
        free.or(handles.keys().next()).copied()
    }
    fn reverse(&self, only: Option<StrandId>) -> Result<(), String> {
        if self.first {
            flip(&mut self.undo.lock().unwrap(), only);
        }
        let mut error = None;
        loop {
            let action = {
                let mut ledger = self.undo.lock().unwrap();
                ledger
                    .iter()
                    .rposition(|u| only.is_none_or(|id| u.id == id))
                    .map(|i| ledger.remove(i))
            };
            let Some(mut a) = action else { break };
            let result = (|| {
                let (vm, q) = self.world.v6_tool(a.id)?.ok_or("无法撤销非 v6 调用")?;
                if !Arc::ptr_eq(&q, &a.queue) {
                    return Err("撤销目标已经换代".to_owned());
                }
                let mut call = Call::new(vm);
                call.undo = true;
                let _turn = self
                    .world
                    .clock
                    .block_on(q.ticket())
                    .map_err(|_| "撤销目标不可用")?;
                let args = Args::Entry(
                    a.this,
                    a.out.args.as_ptr() as usize,
                    a.out.result.as_mut_ptr() as usize,
                );
                if self
                    .world
                    .clock
                    .block_on(call.drive(a.pc, args, &mut Chain::default()))?
                    != 0
                {
                    return Err("backward 调用失败".into());
                }
                Ok(())
            })();
            if let Err(e) = result {
                error.get_or_insert(e);
            }
        }
        error.map_or(Ok(()), Err)
    }
    fn remove(&self, id: StrandId) -> Result<(), String> {
        if self.handles.lock().unwrap().remove(&id).is_some() {
            let result = self.reverse(Some(id));
            // 没有提交的草稿就此放弃。
            for (line, draft) in self.drafts.lock().unwrap().values_mut() {
                if *line == id {
                    *draft = None
                }
            }
            if self
                .world
                .st()
                .strands
                .get(&id)
                .and_then(|s| s.native.as_ref())
                .is_some_and(|n| !n.drafts.lock().unwrap().is_empty())
            {
                self.fail("leak", format!("线 {id} 仍持有草稿"));
            }
            self.world.unweave(id);
            self.events(&self.world);
            result?;
        }
        Ok(())
    }
}

/// 同一根线写了 `commutes` 的几次前后对调，别的留在原来的位置。
fn flip(ledger: &mut [Undo], only: Option<StrandId>) {
    let mut turns: BTreeMap<StrandId, Vec<usize>> = BTreeMap::new();
    for (i, u) in ledger.iter().enumerate() {
        if u.commutes && only.is_none_or(|id| u.id == id) {
            turns.entry(u.id).or_default().push(i);
        }
    }
    for at in turns.values() {
        for (a, b) in at.iter().zip(at.iter().rev()).take(at.len() / 2) {
            ledger.swap(*a, *b);
        }
    }
}

fn signature(params: &[(String, String)], ret: &str) -> String {
    let p = params
        .iter()
        .map(|(k, t)| format!("{k}: {t}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("({p}) -> {ret}")
}
fn load_string(p: u64) -> Result<String, String> {
    let b = guard::copy_in(p as usize, 16).ok_or("测试字符串地址无效")?;
    text(
        u64::from_le_bytes(b[..8].try_into().unwrap()),
        u64::from_le_bytes(b[8..].try_into().unwrap()),
    )
}
impl Program {
    fn target(&self, index: u64) -> Result<&TestTarget, String> {
        self.unit
            .targets
            .get(index as usize)
            .ok_or_else(|| "测试目标越界".into())
    }
    /// `key` 不是空的时，它唯一的 `give` 这一次改叫这个名字。
    fn weave(&self, n: u64, key: String, out: u64) -> Result<(), String> {
        let t = self.target(n)?;
        let name = &t.strand;
        if name
            .split('.')
            .any(|s| s.is_empty() || !s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
        {
            return Err("无效的目标全名".into());
        }
        let rt = &self.run.world;
        let path = self.run.images.join(format!("{name}.xs"));
        let mut p = rt.images.prepare(&path, Arc::default())?;
        let info = &p.plan.native.as_ref().ok_or("需要 v6 镜像")?.info;
        if info.strand != *name {
            return Err(format!("目标名不符 {name}"));
        }
        let (types, diags) = x_xir::check(&info.types);
        if !diags.is_empty() {
            return Err("测试目标类型无效".into());
        }
        for ty in &self.unit.types {
            if types
                .types
                .iter()
                .any(|a| a.name == ty.name && a.kind != ty.kind)
            {
                return Err(format!("目标类型 {} 布局不符", ty.name));
            }
        }
        for tool in &t.tools {
            if info.tools.get(&tool.name) != Some(&signature(&tool.params, &tool.ret)) {
                return Err(format!("目标工具 {} 签名不符", tool.name));
            }
        }
        for g in &t.gives {
            let many = p.plan.native.iter().flat_map(|m| &m.many.gives);
            let given = (p.header.gives.iter())
                .chain(many)
                .find(|a| a.key == g.key)
                .ok_or("目标未提供声明的键")?;
            let iface = self.unit.iface(&g.iface).ok_or("测试接口未声明")?;
            let fields = iface.abi_fields();
            if given.iface.name != g.iface
                || given.iface.major != g.major
                || fields.len() != given.iface.fields.len()
                || !fields.iter().zip(&given.iface.fields).all(|(a, b)| {
                    a.name == b.name && a.ty == b.ty && a.offset == b.offset && a.size == b.size
                })
            {
                return Err(format!("接口 {} 的指纹不符", g.iface));
            }
        }
        if !key.is_empty() {
            let many = p.plan.native.as_ref().map_or(0, |m| m.many.gives.len());
            match (p.header.gives.as_mut_slice(), many) {
                ([give], 0) => give.key = key,
                // 写了 `many` 的不按名字配对，叫什么都一样。
                ([], 1) => {}
                _ => return Err(format!("{name} 不是恰好提供一个接口，不能换名字")),
            }
        }
        let watch = p.plan.native.as_ref().and_then(|m| m.watch.clone());
        if let Some(watch) = watch {
            Arc::make_mut(&mut p.plan).weave = Some(watch.clone().hook(&self.run));
            let mut all = self.run.watches.lock().unwrap();
            all.push((name.clone(), watch));
        }
        let id = {
            let mut st = rt.st();
            st.admit_set(&[p.node()], &HashSet::new())?;
            Runtime::install(&mut st, p)
        };
        self.run.handles.lock().unwrap().insert(id, n as usize);
        if !settle_weave(rt) || rt.state(id) == Some(State::Failed) {
            return Err(format!("{name} 织入失败"));
        }
        copy_out(out as usize, &id.to_le_bytes())
    }
    fn expect(&self, num: u64, ptr: usize) -> Result<(), String> {
        let e = self
            .unit
            .expects
            .get(num as usize)
            .filter(|e| e.id == num)
            .ok_or("expect 编号无效")?;
        let mut layouts = Layouts::new(&self.unit.types);
        let mut values = Vec::new();
        for s in &e.shows {
            let value = (|| {
                let addr = ptr.checked_add(s.offset as usize)?;
                let len = layouts.of_text(&s.ty).ok()?.size as usize;
                if len > MOST {
                    return None;
                }
                let b = guard::copy_in(addr, len)?;
                self.run.codec.show(&self.unit.types, &s.ty, &b).ok()
            })();
            values.push(value.unwrap_or_else(|| "\"（不能显示）\"".into()))
        }
        let mut r = self.run.report.lock().unwrap();
        if r.reason.is_none() {
            r.reason = Some("expect");
            r.expect = Some(num);
            r.values = values
        }
        Ok(())
    }
    fn inactive(&self, id: StrandId) -> Option<String> {
        let st = self.run.world.st();
        let Some(line) = st.strands.get(&id) else {
            return Some(format!("句柄 {id} 对应的线已拆出"));
        };
        if line.state == State::Active {
            return None;
        }
        let missing = line
            .needs
            .iter()
            .filter(|n| !n.optional && st.provider_of(&n.key, id).is_none())
            .map(|n| format!("{}（{}@{}）", n.key, n.iface.name, n.iface.major))
            .collect::<Vec<_>>();
        let mut message = format!("线 {} 没有激活", line.name);
        if !missing.is_empty() {
            message.push_str("，缺少依赖 ");
            message.push_str(&missing.join("、"));
        }
        Some(message)
    }
    fn json(&self, heap: &Heap, id: u64, name: u64, args: u64, ret: u64) -> Result<(), String> {
        let rt = &self.run.world;
        let (status, value) = if let Some(message) = self.inactive(id) {
            (4, message)
        } else {
            self.run
                .codec
                .json(rt, id, &load_string(name)?, &load_string(args)?)
        };
        answer(heap, status, value, ret)
    }
    /// 像用户同意了那样提交。
    async fn approve(&self, heap: &Heap, id: u64, ret: u64) -> Result<(), String> {
        let draft = self.run.drafts.lock().unwrap().remove(&id);
        let (status, value) = match draft {
            None => (4, "这份草稿已经提交过".to_owned()),
            Some((_, Some(draft))) if draft.valid() => match draft.commit(&self.run.world).await {
                Ok(()) => (0, String::new()),
                Err(e) => (2, e),
            },
            Some((line, _)) => {
                self.run.drafts.lock().unwrap().insert(id, (line, None));
                (4, "这份草稿已经作废，出草稿的线拆出了或者停过".to_owned())
            }
        };
        answer(heap, status, value, ret)
    }
}
/// 写出 `{ status: i64, text: String }`。
fn answer(heap: &Heap, status: u64, value: String, ret: u64) -> Result<(), String> {
    let (p, n) = heap.string(value)?;
    let mut out = [0; 24];
    for (dst, v) in out.as_chunks_mut::<8>().0.iter_mut().zip([status, p, n]) {
        *dst = v.to_le_bytes()
    }
    copy_out(ret as usize, &out)
}

impl Program {
    async fn invoke(&self, heap: Arc<Heap>, op: &str, a: abi::Args) -> Result<(), String> {
        let (serve, draft) = (op == "serve", op == "draft");
        // 草稿的编号多占一个字，目标和工具的序号就合用一个字。
        let ([n, idx, id, args, ret], number) = match a {
            [both, id, args, ret, number, _] if draft => {
                ([both & 0xffff_ffff, both >> 32, id, args, ret], number)
            }
            [n, idx, id, args, ret, _] => ([n, idx, id, args, ret], 0),
        };
        let t = self.target(n)?;
        if let Some(message) = self.inactive(id) {
            return Err(message);
        }
        if self.run.handles.lock().unwrap().get(&id) != Some(&(n as usize)) {
            return Err("句柄已经失效或目标不符".into());
        }
        let rt = &self.run.world;
        let (vm, q) = rt.v6_tool(id)?.ok_or("测试需要 v6 入口")?;
        let mut apply = 0;
        let mut commutes = false;
        let (this, pc, back, params, ty) = if serve {
            let give = t
                .gives
                .get((idx >> 32) as usize)
                .ok_or("未声明的 give 键")?;
            let iface = self.unit.iface(&give.iface).ok_or("未声明的接口")?;
            let member = idx as u32 as usize;
            let m = iface.members.get(member).ok_or("未声明的接口成员")?;
            commutes = m.commutes;
            let slot = 1
                + member
                + iface.members[..member]
                    .iter()
                    .filter(|f| f.kind == MemberKind::Act)
                    .count();
            let st = rt.st();
            let line = &st.strands[&id];
            let mut many = line.plan.native.iter().flat_map(|m| &m.many.gives);
            let many = many.any(|g| g.key == give.key);
            // 只有一个时可能换过名字。
            let key = match line.gives.as_slice() {
                [only] if !many => &only.key,
                _ => &give.key,
            };
            let table = line
                .native
                .as_ref()
                .and_then(|s| s.ports.get(key))
                .ok_or("没有提供接口")?;
            (
                table[0],
                table[slot],
                (m.kind == MemberKind::Act).then(|| table[slot + 1]),
                &m.params,
                &m.ret,
            )
        } else {
            let tool = t.tools.get(idx as usize).ok_or("工具序号越界")?;
            let (pc, commit) = *vm.spec.tools.get(&tool.name).ok_or("工具不存在")?;
            apply = commit;
            if (apply != 0) != draft {
                return Err(format!("工具 {} 的调用方式和它的返回类型不符", tool.name));
            }
            (vm.state, pc, None, &tool.params, &tool.ret)
        };
        let mut layouts = Layouts::new(&self.unit.types);
        let fields = params
            .iter()
            .map(|(_, t)| layouts.of_text(t).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        let size = xtype::record(&fields).1.size as usize;
        let len = layouts.of_text(ty).map_err(|e| e.to_string())?.size as usize;
        if size > MOST || len > MOST {
            return Err("测试参数或结果过大".into());
        }
        let bytes = guard::copy_in(args as usize, size).ok_or("测试参数无效")?;
        if !serve {
            self.run
                .codec
                .validate(rt, id, &t.tools[idx as usize].name, &bytes)?;
        }
        let out = ToolOutput {
            args: bytes,
            result: vec![0; len],
            _temp: heap,
            _lease: None,
            draft: draft.then(|| tools::Draft {
                id,
                generation: q.clone(),
                apply,
            }),
        };
        let watch = vm.spec.watch.clone();
        let out = rt.start_entry(vm, q.clone(), pc, this, out)?.await?;
        let write = copy_out(ret as usize, out.bytes());
        if draft {
            write?;
            let saved = rt.store_draft(out, Vec::new(), None)?;
            let key = saved.id();
            self.run
                .drafts
                .lock()
                .unwrap()
                .insert(key, (id, Some(saved)));
            return copy_out(number as usize, &key.to_le_bytes());
        }
        if let Some(pc) = back {
            self.run.undo.lock().unwrap().push(Undo {
                id,
                this,
                pc,
                queue: q,
                out,
                commutes,
                _did: watch.map(|w| w.did(commutes)),
            })
        }
        write
    }
}
impl Call<'_> {
    pub(super) async fn testing(&mut self, op: &str, a: abi::Args) -> Result<u64, String> {
        let p = self
            .vm
            .spec
            .test
            .as_ref()
            .ok_or("测试操作只能由测试入口发起")?;
        let [x, y, z, w, _, _] = a;
        let result = match op {
            "weave" => text(y, z).and_then(|key| p.weave(x, key, w)),
            "remove" => p.run.remove(x),
            "tool" | "serve" | "draft" => p.invoke(self.temp.clone(), op, a).await,
            "approve" => p.approve(&self.temp, x, y).await,
            "tool_json" => p.json(&self.temp, x, y, z, w),
            "expect_fail" => p.expect(x, y as usize),
            _ => return Err("未知测试操作".into()),
        };
        p.run.events(&p.run.world);
        if let Err(e) = result {
            p.run.fail(
                match op {
                    "weave" => "weave",
                    "tool" | "tool_json" | "draft" | "approve" => "tool",
                    _ => "fail",
                },
                e,
            )
        }
        let failed = p.run.report.lock().unwrap().reason.is_some();
        Ok(u64::from(failed))
    }
}
