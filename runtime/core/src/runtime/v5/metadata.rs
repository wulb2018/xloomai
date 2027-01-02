use super::*;
use crate::runtime::membrane::{Declaration, Port};
use crate::runtime::walks;
use std::task::Poll;

/// 镜像和旁边的工具说明是不是同一次编译产生的。不证明来源可信：能同时改两个文件的人可以重算摘要。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolPairing {
    /// 镜像里没有工具。
    #[default]
    NoTools,
    /// 镜像记下了说明的摘要，和旁边的文件相同。
    Verified,
    /// 镜像记下了说明的摘要，旁边的文件不是那一份。工具不能用，线照常织入。
    Mismatched,
    /// 有工具，但找不到或者读不了说明。工具不能用，线照常织入。
    Missing,
    /// 镜像没有记摘要：以前编译的，或者是 ABI v5。说明仍可用，只是核对不了。
    Unrecorded,
}

/// 从镜像复制出的说明，不暴露卸载后可能失效的入口地址。
#[derive(Clone, Debug, Default)]
pub struct ImageInfo {
    pub strand: String,
    /// 镜像文件的 SHA-256，小写十六进制。
    pub digest: String,
    /// 镜像文件的位置。
    pub path: std::path::PathBuf,
    /// 随镜像提供的原文。模型入口仍须核对每个签名，缺失时不影响原生调用。
    /// 和镜像不是同一次编译的不放在这里，原因见 [`ImageInfo::tool_document_error`]。
    pub tool_document: Option<Arc<str>>,
    pub tool_pairing: ToolPairing,
    pub previews: std::collections::BTreeSet<String>,
    pub version: u32,
    pub abi_version: u32,
    pub stateless: bool,
    pub state_size: usize,
    pub state_align: usize,
    pub types: String,
    pub tools: BTreeMap<String, String>,
    /// 由根包授予调用方的网络范围，空集不授予任何主机。
    pub nets: Vec<String>,
    /// 要用的、由宿主保管的 key 的名字。
    pub keys: Vec<String>,
    /// 监听地址到 std.net.Handler@1 的 give 键。
    pub listens: BTreeMap<String, String>,
    pub sources: BTreeMap<String, String>,
    pub fields: BTreeMap<String, (String, usize)>,
}

impl ImageInfo {
    /// 工具说明应在的位置：和镜像同名，扩展名是 `.tools.json`。
    pub fn tool_document_path(&self) -> std::path::PathBuf {
        self.path.with_extension("tools.json")
    }
    /// 有工具，但说明不能用时的原因。
    pub fn tool_document_error(&self) -> Option<String> {
        let file = self.tool_document_path();
        match self.tool_pairing {
            ToolPairing::Mismatched => Some(format!(
                "the tool description and the image are not from the same build; run `x build` again: {}",
                file.display()
            )),
            ToolPairing::Missing => Some(format!("the tool description is missing or cannot be read: {}", file.display())),
            ToolPairing::NoTools | ToolPairing::Verified | ToolPairing::Unrecorded => None,
        }
    }
    /// 说明只读一次，核对和以后的解析用的是同一份字节。`recorded` 是镜像里记下的摘要。
    fn pair_tools(&mut self, recorded: Option<&str>, doc: Doc<'_>) {
        let file;
        let bytes = match doc {
            Doc::Beside => {
                file = std::fs::read(self.tool_document_path()).ok();
                file.as_deref()
            }
            Doc::Given(bytes) => bytes,
        };
        let differs = bytes
            .zip(recorded)
            .is_some_and(|(b, d)| crate::sha256::hex(b) != d);
        let text = bytes.and_then(|b| std::str::from_utf8(b).ok());
        self.tool_pairing = match (&text, recorded) {
            _ if self.tools.is_empty() => ToolPairing::NoTools,
            _ if differs => ToolPairing::Mismatched,
            (None, _) => ToolPairing::Missing,
            (Some(_), Some(_)) => ToolPairing::Verified,
            (Some(_), None) => ToolPairing::Unrecorded,
        };
        self.tool_document = text.filter(|_| !differs).map(Arc::from);
    }
}

#[derive(Default)]
pub(crate) struct Metadata {
    pub(in crate::runtime) proxy: Option<remote::Proxy>,
    pub(super) remotes: HashMap<String, Arc<remote::Contract>>,
    pub(crate) info: ImageInfo,
    pub(super) test: Option<testing::Program>,
    /// 只有给 `x test` 编译的镜像才有。
    pub(super) watch: Option<Arc<testing::Watch>>,
    pub(super) places: Option<places::Table>,
    pub(super) keeps: Vec<keep::Field>,
    /// 有 `keep` 时是整个类型表的原文，和数据一起存盘。
    pub(super) keep_types: Arc<str>,
    pub(super) functions: HashMap<usize, (u32, usize, usize)>,
    pub(super) needs: Vec<String>,
    pub(in crate::runtime) many: walks::Ports,
    pub(super) bools: HashMap<String, Vec<usize>>,
    pub(super) fields: HashMap<(usize, usize), (String, bool)>,
    pub(super) acts: HashSet<(String, String)>,
    pub(super) tools: HashMap<String, (usize, usize)>,
}

impl Metadata {
    /// 序号是 `port` 的依赖，写了 `many` 时才有。
    pub(in crate::runtime) fn many(&self, port: usize) -> Option<&Need> {
        let key = self.needs.get(port)?;
        self.many.needs.iter().find(|n| n.key == *key)
    }
    /// 能不能列进 `need` 的名单：写了 `many`，接口和主版本相同。
    pub(in crate::runtime) fn gives_many(&self, need: &Need) -> Option<&Give> {
        let same = |g: &&Give| g.iface.name == need.iface.name && g.iface.major == need.iface.major;
        self.many.gives.iter().find(same)
    }
    pub(in crate::runtime) fn has_keeps(&self) -> bool {
        !self.keeps.is_empty()
    }
    pub(super) fn layout(&self, pc: usize, role: u32) -> Result<Option<(usize, usize)>, String> {
        if self.info.abi_version != v6::VERSION {
            return Ok(None);
        }
        match self.functions.get(&pc) {
            Some(&(r, _, _)) if r == role => Ok(None),
            Some(&(r, size, align))
                if matches!(
                    (role, r),
                    (v6::ENTRY, v6::STEP_CALL)
                        | (v6::BRANCH, v6::STEP_BRANCH)
                        | (v6::THUNK, v6::STEP_BODY)
                ) =>
            {
                Ok(Some((size, align)))
            }
            _ => Err(
                "the v6 entry is not in the function table, or its frame has the wrong use".into(),
            ),
        }
    }
}

fn frame(n: usize, align: usize) -> Result<(), String> {
    if align > 4096
        || std::alloc::Layout::from_size_align(n, align).is_err()
        || !n.is_multiple_of(align)
    {
        return Err("invalid v5 state or frame layout".into());
    }
    Ok(())
}

impl Runtime {
    pub fn image_info(&self, id: StrandId) -> Option<ImageInfo> {
        Some(
            self.st()
                .strands
                .get(&id)?
                .plan
                .native
                .as_ref()?
                .info
                .clone(),
        )
    }
}

impl Images {
    pub(in crate::runtime) fn prepare_v5(
        &self,
        lib: &Image,
        desc: *const StrandDesc,
        h: &Header,
        plan: Arc<Plan>,
        source: Option<(&[u8], &std::path::Path, Doc<'_>)>,
    ) -> Result<Arc<Plan>, Reject> {
        let version = unsafe { (*desc).abi_version };
        if self.clock.is_virtual() && version != v6::VERSION {
            return Err(self.clock.offline("tests only accept v6 images").into());
        }
        if version < abi::VERSION || plan.native.is_some() {
            return Ok(plan);
        }
        let d = unsafe { &lib.table(desc.cast::<abi::Descriptor>(), 1)?[0] };
        frame(d.state_size, d.state_align)?;
        frame(d.base.frame_size, d.base.frame_align)?;
        if d.base.frame_size < 4 {
            return Err("the v5 activation frame has no resume point".into());
        }
        let mut m = Metadata {
            info: ImageInfo {
                strand: h.name.clone(),
                digest: source.map_or_else(String::new, |(bytes, _, _)| crate::sha256::hex(bytes)),
                path: source.map(|(_, p, _)| p.into()).unwrap_or_default(),
                version: d.version,
                abi_version: version,
                state_size: d.state_size,
                state_align: d.state_align,
                types: lib.text(d.types)?,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut p = (*plan).clone();
        let mut interfaces = h.needs.iter();
        let mut membranes = HashSet::new();
        let mut optional = HashSet::new();
        let mut paths = HashSet::new();
        let mut features = false;
        let mut types = None;
        let mut migrations = Vec::new();
        let mut state = Vec::new();
        let mut test_header = None;
        let mut tests = vec![];
        let mut tool_doc = None;
        for r in unsafe { lib.table(d.rows, d.count)? } {
            if r.kind == v6::LINES && version == v6::VERSION {
                if m.places.is_some() {
                    return Err("the image has two source location tables".into());
                }
                m.places = Some(places::Table::parse(lib, r)?);
                continue;
            }
            let key = lib.text(r.key)?;
            let value = lib.text(r.value)?;
            if key.is_empty()
                || [r.entry, r.apply]
                    .into_iter()
                    .any(|pc| pc != 0 && !lib.owns_code(pc))
            {
                return Err("invalid name or code address in the v5 extension table".into());
            }
            match r.kind {
                v6::FEATURES if version == v6::VERSION => {
                    if features
                        || r.flags > 1
                        || (r.flags == 1 && d.state_size != 0)
                        || r.entry != 0
                        || r.apply != 0
                    {
                        return Err("invalid v6 stateless mark or state region".into());
                    }
                    m.info.stateless = r.flags == 1;
                    features = true;
                }
                v6::FUNCTION if version == v6::VERSION => {
                    let min = match r.flags {
                        v6::ENTRY | v6::THUNK | v6::BRANCH => 0,
                        v6::STEP_CALL => 32,
                        v6::STEP_BODY => 16,
                        v6::STEP_BRANCH => 24,
                        _ => return Err("invalid use of a v6 function".into()),
                    };
                    if min != 0 {
                        frame(r.a, r.b)?;
                    }
                    if r.entry == 0
                        || r.apply != 0
                        || (min == 0 && (r.a != 0 || r.b != 0))
                        || (min != 0 && (r.a < min || r.b < 8))
                        || m.functions.insert(r.entry, (r.flags, r.a, r.b)).is_some()
                    {
                        return Err("invalid entry or frame in the v6 function table".into());
                    }
                }
                v6::TEST_UNIT if version == v6::VERSION => {
                    if self.testing.is_none() || test_header.is_some() || key != h.name {
                        return Err("a test image can only be loaded by xtest".into());
                    }
                    test_header = Some(value);
                }
                v6::TEST_ENTRY if version == v6::VERSION => tests.push((key, r.entry)),
                v6::NET | v6::KEY | v6::LISTEN if version == v6::VERSION => {
                    if r.flags != 0 || r.a != 0 || r.b != 0 || r.entry != 0 || r.apply != 0 {
                        return Err(
                            "a network declaration has a reserved field that is not zero".into(),
                        );
                    }
                    if r.kind == v6::NET {
                        x_xir::check_net_pattern(&key)?;
                        if !value.is_empty() {
                            return Err("a `net` declaration cannot have a target key".into());
                        }
                        m.info.nets.push(key);
                    } else if r.kind == v6::KEY {
                        x_xir::check_key_name(&key)
                            .map_err(|e| format!("invalid key declaration in the image: {e}"))?;
                        if !value.is_empty() || m.info.keys.contains(&key) {
                            return Err(format!(
                                "the declaration of key {key} is duplicated or has a target key"
                            )
                            .into());
                        }
                        let client =
                            |n: &Need| x_xir::is_net_client(&n.iface.name) && n.iface.major == 1;
                        if !h.needs.iter().any(client) {
                            return Err(format!(
                                "key {key} is declared, but there is no dependency on version 1 of std.net.Http, std.net.Live or std.net.Socket"
                            )
                            .into());
                        }
                        m.info.keys.push(key);
                    } else {
                        x_xir::check_listen_addr(&key)?;
                        if !h.gives.iter().any(|g| {
                            g.key == value
                                && g.iface.name == x_xir::NET_HANDLER
                                && g.iface.major == 1
                        }) {
                            return Err(format!(
                                "{value} in listen {key} does not provide std.net.Handler@1"
                            )
                            .into());
                        }
                        if m.info.listens.insert(key.clone(), value).is_some() {
                            return Err(format!("duplicate listen address {key}").into());
                        }
                    }
                }
                v6::KEEP if version == v6::VERSION => {
                    if types.is_none() {
                        let (unit, errors) = x_xir::check(&m.info.types);
                        if !errors.is_empty() {
                            return Err("invalid `keep` type table".into());
                        }
                        types = Some(x_xir::TypeTable::new(unit.types));
                    }
                    m.keeps.push(keep::Field::parse(
                        key,
                        &value,
                        r,
                        types.as_ref().unwrap().layouts(),
                        d.state_size,
                    )?);
                }
                v6::STATE if version == v6::VERSION => {
                    if r.flags != 0 || r.b != 0 || r.entry != 0 || r.apply != 0 {
                        return Err("the field table has a reserved field that is not zero".into());
                    }
                    state.push((key, value, r.a));
                }
                v6::MIGRATE if version == v6::VERSION => {
                    if r.flags != 0 || r.apply != 0 || r.a != 0 || r.b != 0 || value.is_empty() {
                        return Err("invalid `migrate` row".into());
                    }
                    migrations.push((key, value, r.entry));
                }
                abi::NEED => {
                    let many = r.flags == 4 && version == v6::VERSION;
                    if m.needs.contains(&key) || (r.flags > 3 && !many) {
                        return Err("duplicate v5 dependency or invalid flags".into());
                    }
                    if r.flags & 2 != 0 {
                        membranes.insert(key.clone());
                        if r.flags & 1 != 0 {
                            optional.insert(key.clone());
                        }
                    } else {
                        let n = interfaces.next().ok_or("extra v5 interface dependency")?;
                        if n.key != key
                            || n.optional != (r.flags & 1 != 0)
                            || n.iface.name != value
                            || n.iface.major as usize != r.a
                        {
                            return Err("the order or version of the v5 dependencies does not match the interfaces".into());
                        }
                        if many {
                            m.many.needs.push(n.clone())
                        }
                    }
                    m.needs.push(key);
                }
                v6::MANY if version == v6::VERSION => {
                    let at = h.gives.iter().position(|g| g.key == key);
                    let at = at.ok_or("`many` is on a key that is not provided")?;
                    if m.many.order.is_empty() {
                        m.many.order = vec![false; h.gives.len()]
                    }
                    if std::mem::replace(&mut m.many.order[at], true) || !value.is_empty() {
                        return Err("a `many` row is duplicated or has extra content".into());
                    }
                }
                v6::TOOL_DOC if version == v6::VERSION => {
                    let hex = |c: u8| matches!(c, b'0'..=b'9' | b'a'..=b'f');
                    if key != v6::TOOL_DOC_KEY || value.len() != 64 || !value.bytes().all(hex) {
                        return Err("invalid digest of the tool description".into());
                    }
                    if r.flags != 0 || r.a != 0 || r.b != 0 || r.entry != 0 || r.apply != 0 {
                        return Err("the digest of the tool description has a reserved field that is not zero".into());
                    }
                    if tool_doc.replace(value).is_some() {
                        return Err("the image has two digests of the tool description".into());
                    }
                }
                abi::SOURCE => {
                    if !membranes.remove(&key) || value.is_empty() {
                        return Err("invalid membrane source".into());
                    }
                    m.info.sources.insert(key, value);
                }
                abi::FIELD => {
                    let (port, _) = key.split_once('.').ok_or("a membrane field has no port")?;
                    let i = m
                        .needs
                        .iter()
                        .position(|s| s == port)
                        .ok_or("a membrane dependency does not exist")?;
                    if !m.info.sources.contains_key(port)
                        || !matches!(r.flags, 0 | 1 | 3 | 5 | 7)
                        || m.fields
                            .insert((i, r.b), (key.clone(), r.flags & 4 != 0))
                            .is_some()
                        || m.info
                            .fields
                            .insert(key.clone(), (value.clone(), r.a))
                            .is_some()
                    {
                        return Err("invalid membrane field declaration".into());
                    }
                    if types.is_none() {
                        let (unit, errors) = x_xir::check(&m.info.types);
                        if !errors.is_empty() && !m.info.types.is_empty() {
                            return Err("invalid membrane type table".into());
                        }
                        types = Some(x_xir::TypeTable::new(unit.types));
                    }
                    if self.clock.is_virtual()
                        && !p.fields.iter().chain(&p.inputs).any(|f| f.name() == key)
                    {
                        let why = format!(
                            "membrane field {key} is not bound; refused to open real shared memory"
                        );
                        return Err(self.clock.offline(why).into());
                    }
                    let bound = self.membranes.bind(
                        &mut p,
                        types.as_ref().unwrap().layouts(),
                        Declaration {
                            key: &key,
                            source: &m.info.sources[port],
                            offset: r.a,
                            ty: &value,
                            flags: r.flags,
                        },
                    );
                    let bools = bound.map_err(Reject::Assembly)?;
                    m.bools.insert(key, bools);
                }
                abi::ACT => {
                    let many = |n: &&Need| m.many.needs.iter().any(|o| o.key == n.key);
                    let field = h
                        .needs
                        .iter()
                        .find(|n| n.key == key && !many(n))
                        .and_then(|n| {
                            n.iface
                                .fields
                                .iter()
                                .find(|f| f.name == value && f.ty.starts_with("act("))
                        })
                        .ok_or("undeclared `act` member")?;
                    if !m.acts.insert((key.clone(), value.clone())) {
                        return Err("duplicate `act` access".into());
                    }
                    p = p.act(&key, &value, field.ty.ends_with(" commutes"));
                }
                abi::TOOL => {
                    if r.entry == 0
                        || r.flags != u32::from(r.apply != 0)
                        || m.tools.insert(key.clone(), (r.entry, r.apply)).is_some()
                    {
                        return Err("a tool entry is invalid or duplicated".into());
                    }
                    if r.apply != 0 {
                        m.info.previews.insert(key.clone());
                    }
                    m.info.tools.insert(key, value);
                }
                abi::DURING => {
                    frame(r.a, r.b)?;
                    let path: Vec<_> = key.split(' ').collect();
                    if r.entry == 0
                        || r.a < 4
                        || !paths.insert(key.clone())
                        || path.iter().any(|k| {
                            !m.needs.iter().any(|n| n == k)
                                || m.many.needs.iter().any(|n| n.key == *k)
                        })
                    {
                        return Err("invalid path or entry of `during`".into());
                    }
                    let weak = self.inner.clone();
                    let (entry, size, align) = (r.entry, r.a, r.b);
                    let live = self.live_region_bytes.clone();
                    p = p.during_steps(&path, move || {
                        let weak = weak.clone();
                        let heap = Heap::new(live.clone());
                        let frame = heap.alloc(size, align);
                        let mut journal = Journal::default();
                        let mut task = None;
                        let temp = Heap::new(live.clone());
                        move |cx, w| {
                            let _keep = &heap;
                            let vm = Vm::get(&weak.upgrade().ok_or("the host is gone")?, cx.id)?;
                            if vm.spec.info.abi_version == v6::VERSION {
                                let ptr = frame.clone()?;
                                let running = task.get_or_insert_with(|| {
                                    super::steps::ScopeJob::new(vm, entry, ptr, Some(heap.clone()))
                                });
                                return running.poll(w).map(|result| {
                                    result.map(|effects| cx.effects.append(effects))
                                });
                            }
                            let mut call = Call::new(vm);
                            call.temp = temp.clone();
                            call.waker = Some(w.clone());
                            call.journal = std::mem::take(&mut journal);
                            let rc = call.invoke(entry, Args::Step(frame.clone()?))?;
                            match rc {
                                DONE => {
                                    cx.effects.append(call.finish()?);
                                    Poll::Ready(Ok(()))
                                }
                                YIELD | PENDING => {
                                    journal = call.journal;
                                    if rc == YIELD {
                                        w.wake_by_ref()
                                    }
                                    Poll::Pending
                                }
                                _ => Poll::Ready(Err(format!("`during` returned {rc}"))),
                            }
                        }
                    });
                }
                _ => return Err("unknown row in the v5 extension table".into()),
            }
        }
        if tool_doc.is_some() && m.info.tools.is_empty() {
            return Err("the image has no tools but has a digest of a tool description".into());
        }
        if let Some((_, _, doc)) = source {
            m.info.pair_tools(tool_doc.as_deref(), doc);
        }
        let given = h.gives.iter().zip(&m.many.order);
        m.many.gives = given
            .filter(|(_, many)| **many)
            .map(|(g, _)| g.clone())
            .collect();
        if interfaces.next().is_some() || !membranes.is_empty() {
            return Err("the v5 dependency table is not complete".into());
        }
        if test_header.is_some() || !tests.is_empty() || self.testing.is_some() {
            let run = self
                .testing
                .clone()
                .ok_or("a test image can only be loaded by xtest")?;
            let (unit, diags) = x_xir::text::parse(&test_header.ok_or("xtest needs a test unit")?);
            if !diags.is_empty()
                || !unit.test
                || unit.name != h.name
                || unit.tests.len() != tests.len()
            {
                return Err("invalid test unit header".into());
            }
            for (decl, (name, pc)) in unit.tests.iter().zip(&tests) {
                let (size, align) = m
                    .layout(*pc, v6::ENTRY)?
                    .ok_or("a test function must be a `step` call")?;
                if decl.func != *name || size > d.base.frame_size || align > d.base.frame_align {
                    return Err("the test entry or layout does not match".into());
                }
            }
            let pc = tests.get(run.number).ok_or("test number out of bounds")?.1;
            m.test = Some(testing::Program { unit, run, pc });
        }
        for (key, source) in &m.info.sources {
            let (bound, given): (Vec<_>, Vec<_>) = m
                .info
                .fields
                .keys()
                .filter(|k| k.split_once('.').is_some_and(|(p, _)| p == key))
                .map(|k| (k, p.shared.get(k)))
                .partition(|(_, b)| b.is_some());
            if let (Some((shared, _)), Some((own, _))) = (bound.first(), given.first()) {
                return Err(Reject::Assembly(format!(
                    "the host provides {own} of membrane {key}, but not {shared}; provide both, or use the shared region for both"
                )));
            }
            // 空膜也有来去。字段都由宿主直接提供的膜不打开共享区。
            let source = if let Some((_, Some(b))) = bound.first() {
                Some(b.source().clone())
            } else if !given.is_empty() {
                None
            } else if self.clock.is_virtual() {
                let why = format!("refused to open the real shared region {source}");
                return Err(self.clock.offline(why).into());
            } else {
                Some(self.membranes.source(source).map_err(Reject::Assembly)?)
            };
            let port = Port {
                key: key.clone(),
                optional: optional.contains(key),
                source,
                fields: bound
                    .into_iter()
                    .filter_map(|(name, b)| Some((name.clone(), b?.range())))
                    .collect(),
            };
            // 已经在的话现在就查，不合适的镜像不用先换下旧版本才知道。
            if port.present().is_some() {
                port.check().map_err(Reject::Assembly)?;
            }
            p.membranes.push(port);
        }
        if version == v6::VERSION {
            if !features {
                return Err("missing v6 feature table".into());
            }
            net::validate(h, &m)?;
            project::validate(h, &m)?;
            allowed::validate(h, &m)?;
            remote::prepare(h, &mut m)?;
            if self.clock.is_virtual() {
                for n in h
                    .needs
                    .iter()
                    .filter(|n| !n.optional && x_xir::is_net_client(&n.iface.name))
                {
                    let inner = self.inner.upgrade().ok_or("the host is gone")?;
                    let provider = Locked::new(&inner).provider_of(&n.key, 0);
                    if provider.is_none() {
                        let why = format!(
                            "weave a fake provider for {} ({}) first",
                            n.key, n.iface.name
                        );
                        return Err(self.clock.offline(why).into());
                    }
                }
            }
            keep::validate(&mut m, migrations)?;
            if !state.is_empty() {
                let watch = testing::Watch::new(state, &m.info.types, d.state_size)?;
                m.watch = Some(Arc::new(watch));
            }
            if m.has_keeps() {
                m.keep_types = m.info.types.as_str().into();
            }
            for &(entry, apply) in m.tools.values() {
                m.layout(entry, v6::ENTRY)?;
                if apply != 0 {
                    m.layout(apply, v6::ENTRY)?;
                }
            }
        }
        p.native = Some(Arc::new(m));
        Ok(Arc::new(p))
    }
}
