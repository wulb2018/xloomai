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
    /// 从源镜像旁读取的原文。模型入口仍须核对每个签名，缺失时不影响原生调用。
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
                "工具说明和镜像不是同一次编译的，请重新运行 x build：{}",
                file.display()
            )),
            ToolPairing::Missing => Some(format!("缺少工具说明，或者读不了：{}", file.display())),
            ToolPairing::NoTools | ToolPairing::Verified | ToolPairing::Unrecorded => None,
        }
    }
    /// 说明只读一次，核对和以后的解析用的是同一份字节。`recorded` 是镜像里记下的摘要。
    fn pair_tools(&mut self, recorded: Option<&str>) {
        let bytes = std::fs::read(self.tool_document_path()).ok();
        let same = |b: &Vec<u8>| recorded.is_none_or(|d| crate::sha256::hex(b) == d);
        let differs = bytes.as_ref().is_some_and(|b| !same(b));
        let text = bytes.and_then(|b| String::from_utf8(b).ok());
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
            _ => Err("v6 入口不在函数表中或帧用途不符".into()),
        }
    }
}

fn frame(n: usize, align: usize) -> Result<(), String> {
    if align > 4096
        || std::alloc::Layout::from_size_align(n, align).is_err()
        || !n.is_multiple_of(align)
    {
        return Err("v5 状态区或帧布局无效".into());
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
        source: Option<(&[u8], &std::path::Path)>,
    ) -> Result<Arc<Plan>, Reject> {
        let version = unsafe { (*desc).abi_version };
        if self.clock.is_virtual() && version != v6::VERSION {
            return Err("offline：测试只接受 v6 镜像".into());
        }
        if version < abi::VERSION || plan.native.is_some() {
            return Ok(plan);
        }
        let d = unsafe { &lib.table(desc.cast::<abi::Descriptor>(), 1)?[0] };
        frame(d.state_size, d.state_align)?;
        frame(d.base.frame_size, d.base.frame_align)?;
        if d.base.frame_size < 4 {
            return Err("v5 激活帧缺少恢复点".into());
        }
        let mut m = Metadata {
            info: ImageInfo {
                strand: h.name.clone(),
                digest: source.map_or_else(String::new, |(bytes, _)| crate::sha256::hex(bytes)),
                path: source.map(|(_, p)| p.into()).unwrap_or_default(),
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
                    return Err("镜像里有两份源码位置表".into());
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
                return Err("v5 扩展表名字或代码地址无效".into());
            }
            match r.kind {
                v6::FEATURES if version == v6::VERSION => {
                    if features
                        || r.flags > 1
                        || (r.flags == 1 && d.state_size != 0)
                        || r.entry != 0
                        || r.apply != 0
                    {
                        return Err("v6 无状态标记或状态区无效".into());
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
                        _ => return Err("v6 函数用途无效".into()),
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
                        return Err("v6 函数表入口或帧无效".into());
                    }
                }
                v6::TEST_UNIT if version == v6::VERSION => {
                    if self.testing.is_none() || test_header.is_some() || key != h.name {
                        return Err("测试镜像只允许通过 xtest 加载".into());
                    }
                    test_header = Some(value);
                }
                v6::TEST_ENTRY if version == v6::VERSION => tests.push((key, r.entry)),
                v6::NET | v6::KEY | v6::LISTEN if version == v6::VERSION => {
                    if r.flags != 0 || r.a != 0 || r.b != 0 || r.entry != 0 || r.apply != 0 {
                        return Err("网络声明含非零保留字段".into());
                    }
                    if r.kind == v6::NET {
                        x_xir::check_net_pattern(&key)?;
                        if !value.is_empty() {
                            return Err("net 声明不接受目标键".into());
                        }
                        m.info.nets.push(key);
                    } else if r.kind == v6::KEY {
                        x_xir::check_key_name(&key)
                            .map_err(|e| format!("镜像里 key 的声明有误，{e}"))?;
                        if !value.is_empty() || m.info.keys.contains(&key) {
                            return Err(format!("key {key} 的声明重复或含目标键").into());
                        }
                        let client =
                            |n: &Need| x_xir::is_net_client(&n.iface.name) && n.iface.major == 1;
                        if !h.needs.iter().any(client) {
                            return Err(format!(
                                "声明了 key {key}，但没有需要 std.net.Http、std.net.Live 或 std.net.Socket 的 @1"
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
                                "listen {key} 的 {value} 没有提供 std.net.Handler@1"
                            )
                            .into());
                        }
                        if m.info.listens.insert(key.clone(), value).is_some() {
                            return Err(format!("listen 地址重复 {key}").into());
                        }
                    }
                }
                v6::KEEP if version == v6::VERSION => {
                    if types.is_none() {
                        let (unit, errors) = x_xir::check(&m.info.types);
                        if !errors.is_empty() {
                            return Err("keep 类型表无效".into());
                        }
                        types = Some(unit.types);
                    }
                    m.keeps.push(keep::Field::parse(
                        key,
                        &value,
                        r,
                        types.as_deref().unwrap(),
                        d.state_size,
                    )?);
                }
                v6::STATE if version == v6::VERSION => {
                    if r.flags != 0 || r.b != 0 || r.entry != 0 || r.apply != 0 {
                        return Err("字段表含非零保留字段".into());
                    }
                    state.push((key, value, r.a));
                }
                v6::MIGRATE if version == v6::VERSION => {
                    if r.flags != 0 || r.apply != 0 || r.a != 0 || r.b != 0 || value.is_empty() {
                        return Err("migrate 行无效".into());
                    }
                    migrations.push((key, value, r.entry));
                }
                abi::NEED => {
                    let many = r.flags == 4 && version == v6::VERSION;
                    if m.needs.contains(&key) || (r.flags > 3 && !many) {
                        return Err("v5 依赖重复或标志无效".into());
                    }
                    if r.flags & 2 != 0 {
                        membranes.insert(key.clone());
                        if r.flags & 1 != 0 {
                            optional.insert(key.clone());
                        }
                    } else {
                        let n = interfaces.next().ok_or("v5 多余的接口依赖")?;
                        if n.key != key
                            || n.optional != (r.flags & 1 != 0)
                            || n.iface.name != value
                            || n.iface.major as usize != r.a
                        {
                            return Err("v5 依赖顺序或版本与接口不符".into());
                        }
                        if many {
                            m.many.needs.push(n.clone())
                        }
                    }
                    m.needs.push(key);
                }
                v6::MANY if version == v6::VERSION => {
                    let at = h.gives.iter().position(|g| g.key == key);
                    let at = at.ok_or("many 写在没有的提供键上")?;
                    if m.many.order.is_empty() {
                        m.many.order = vec![false; h.gives.len()]
                    }
                    if std::mem::replace(&mut m.many.order[at], true) || !value.is_empty() {
                        return Err("many 行重复或含多余内容".into());
                    }
                }
                v6::TOOL_DOC if version == v6::VERSION => {
                    let hex = |c: u8| matches!(c, b'0'..=b'9' | b'a'..=b'f');
                    if key != v6::TOOL_DOC_KEY || value.len() != 64 || !value.bytes().all(hex) {
                        return Err("工具说明的摘要无效".into());
                    }
                    if r.flags != 0 || r.a != 0 || r.b != 0 || r.entry != 0 || r.apply != 0 {
                        return Err("工具说明的摘要含非零保留字段".into());
                    }
                    if tool_doc.replace(value).is_some() {
                        return Err("镜像里有两份工具说明的摘要".into());
                    }
                }
                abi::SOURCE => {
                    if !membranes.remove(&key) || value.is_empty() {
                        return Err("无效的膜来源".into());
                    }
                    m.info.sources.insert(key, value);
                }
                abi::FIELD => {
                    let (port, _) = key.split_once('.').ok_or("膜字段缺少端口")?;
                    let i = m
                        .needs
                        .iter()
                        .position(|s| s == port)
                        .ok_or("膜依赖不存在")?;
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
                        return Err("膜字段声明无效".into());
                    }
                    if types.is_none() {
                        let (unit, errors) = x_xir::check(&m.info.types);
                        if !errors.is_empty() && !m.info.types.is_empty() {
                            return Err("膜类型表无效".into());
                        }
                        types = Some(unit.types);
                    }
                    if self.clock.is_virtual()
                        && !p.fields.iter().chain(&p.inputs).any(|f| f.name() == key)
                    {
                        return Err(
                            format!("offline：未绑定的膜字段 {key}，拒绝打开真实共享内存").into(),
                        );
                    }
                    let bound = self.membranes.bind(
                        &mut p,
                        types.as_deref().unwrap(),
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
                        .ok_or("未声明的 act 成员")?;
                    if !m.acts.insert((key.clone(), value.clone())) {
                        return Err("重复的 act 占用".into());
                    }
                    p = p.act(&key, &value, field.ty.ends_with(" commutes"));
                }
                abi::TOOL => {
                    if r.entry == 0
                        || r.flags != u32::from(r.apply != 0)
                        || m.tools.insert(key.clone(), (r.entry, r.apply)).is_some()
                    {
                        return Err("工具入口无效或重复".into());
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
                        return Err("during 路径或入口无效".into());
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
                            let vm = Vm::get(&weak.upgrade().ok_or("宿主已释放")?, cx.id)?;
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
                                _ => Poll::Ready(Err(format!("during 返回 {rc}"))),
                            }
                        }
                    });
                }
                _ => return Err("未知的 v5 扩展表项".into()),
            }
        }
        if tool_doc.is_some() && m.info.tools.is_empty() {
            return Err("镜像没有工具，却有工具说明的摘要".into());
        }
        if source.is_some() {
            m.info.pair_tools(tool_doc.as_deref());
        }
        let given = h.gives.iter().zip(&m.many.order);
        m.many.gives = given
            .filter(|(_, many)| **many)
            .map(|(g, _)| g.clone())
            .collect();
        if interfaces.next().is_some() || !membranes.is_empty() {
            return Err("v5 依赖表不完整".into());
        }
        if test_header.is_some() || !tests.is_empty() || self.testing.is_some() {
            let run = self
                .testing
                .clone()
                .ok_or("测试镜像只允许通过 xtest 加载")?;
            let (unit, diags) = x_xir::text::parse(&test_header.ok_or("xtest 需要测试单元")?);
            if !diags.is_empty()
                || !unit.test
                || unit.name != h.name
                || unit.tests.len() != tests.len()
            {
                return Err("测试单元头部无效".into());
            }
            for (decl, (name, pc)) in unit.tests.iter().zip(&tests) {
                let (size, align) = m
                    .layout(*pc, v6::ENTRY)?
                    .ok_or("测试函数必须是 step call")?;
                if decl.func != *name || size > d.base.frame_size || align > d.base.frame_align {
                    return Err("测试入口或布局不符".into());
                }
            }
            let pc = tests.get(run.number).ok_or("测试序号越界")?.1;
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
                    "膜 {key} 的 {own} 由宿主提供，{shared} 却没有。要么都提供，要么都用共享区"
                )));
            }
            // 空膜也有来去。字段都由宿主直接提供的膜不打开共享区。
            let source = if let Some((_, Some(b))) = bound.first() {
                Some(b.source().clone())
            } else if !given.is_empty() {
                None
            } else if self.clock.is_virtual() {
                return Err(format!("offline：拒绝打开真实共享区 {source}").into());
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
                return Err("缺少 v6 特性表".into());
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
                    let inner = self.inner.upgrade().ok_or("宿主已释放")?;
                    let provider = Locked::new(&inner).provider_of(&n.key, 0);
                    if provider.is_none() {
                        return Err(format!(
                            "offline：请先为 {} 织入假的 {} 提供方",
                            n.key, n.iface.name
                        )
                        .into());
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
