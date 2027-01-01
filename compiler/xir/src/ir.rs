//! XIR 的数据结构（spec/xir.md）。
//!
//! 名字（函数、数据、块、依赖键、成员、字段）一律按字符串保存，与文本格式一一对应；
//! 需要序号时用 [`Unit::need_index`]、[`Iface::member_index`] 等方法换算。

use std::fmt;

/// 源码位置（文本格式里的行、列，从 1 开始）。由程序直接构造的 XIR 没有位置，是 `(0, 0)`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

/// 机器类型（第 2 节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MType {
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    Ptr,
}

impl MType {
    pub const ALL: [MType; 7] = [MType::I8, MType::I16, MType::I32, MType::I64, MType::F32, MType::F64, MType::Ptr];

    pub fn name(self) -> &'static str {
        match self {
            MType::I8 => "i8",
            MType::I16 => "i16",
            MType::I32 => "i32",
            MType::I64 => "i64",
            MType::F32 => "f32",
            MType::F64 => "f64",
            MType::Ptr => "ptr",
        }
    }

    pub fn from_name(s: &str) -> Option<MType> {
        MType::ALL.into_iter().find(|t| t.name() == s)
    }

    pub fn is_int(self) -> bool {
        matches!(self, MType::I8 | MType::I16 | MType::I32 | MType::I64)
    }

    pub fn is_float(self) -> bool {
        matches!(self, MType::F32 | MType::F64)
    }

    /// 字节数。
    pub fn bytes(self) -> u32 {
        match self {
            MType::I8 => 1,
            MType::I16 => 2,
            MType::I32 | MType::F32 => 4,
            MType::I64 | MType::F64 | MType::Ptr => 8,
        }
    }
}

impl fmt::Display for MType {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// 一个 XIR 单元：一根线的镜像需要的全部内容（第 4 节），或者一个库单元（4.1）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Unit {
    /// 版本行写的版本。读入时接受 0.1 和 0.2，打印时照写（13.10）。
    pub version: Version,
    /// 线的全名；库单元是模块的全名。
    pub name: String,
    /// 库单元：只有函数和它们用到的声明，没有线的头部，不能链接成镜像（4.1）。
    pub library: bool,
    /// 源文件（`source 编号 "路径"`，13.12）：`Op::At` 用编号引用，编号就是在这里的位置。
    pub sources: Vec<Source>,
    pub types: Vec<TypeDecl>,
    pub ifaces: Vec<Iface>,
    pub membranes: Vec<Membrane>,
    pub data: Vec<Data>,
    pub externs: Vec<Extern>,
    /// 线的头部。库单元没有，其他单元必须有。
    pub strand: Option<Strand>,
    pub funcs: Vec<Func>,
    /// 测试单元（`unit "模块.tests" test`，第 14 节）：没有线的头部，只有测试宿主能运行。
    pub test: bool,
    /// 测试单元的头部（14.1），按出现的顺序。
    pub targets: Vec<TestTarget>,
    pub tests: Vec<TestDecl>,
    pub expects: Vec<Expect>,
}

/// `source 编号 "路径"`（13.12）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Source {
    pub path: String,
    pub pos: Pos,
}

/// `target tN "线的全名" { tool ...; give ... }`（14.1）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TestTarget {
    /// 单元里的名字，例如 `t0`。
    pub name: String,
    /// 线的全名。
    pub strand: String,
    pub tools: Vec<TargetTool>,
    pub gives: Vec<Give>,
    pub pos: Pos,
}

/// `target` 块里的 `tool 名字(参数: "类型", ...) -> "类型"`：只有签名，不写函数。
#[derive(Debug, Clone, PartialEq)]
pub struct TargetTool {
    pub name: String,
    pub params: Vec<(String, String)>,
    pub ret: String,
    pub pos: Pos,
}

/// `test "说明" @函数 at "文件:行:列"`（14.1）。
#[derive(Debug, Clone, PartialEq)]
pub struct TestDecl {
    pub desc: String,
    pub func: String,
    /// 源码里的位置。
    pub at: String,
    pub pos: Pos,
}

/// `expect 编号 at "位置" "源码" { show ... }`（14.1）。
#[derive(Debug, Clone, PartialEq)]
pub struct Expect {
    pub id: u64,
    pub at: String,
    pub source: String,
    pub shows: Vec<Show>,
    pub pos: Pos,
}

/// `show "源码" "类型" at 偏移`：失败时显示的一个值在值记录里的位置。
#[derive(Debug, Clone, PartialEq)]
pub struct Show {
    pub source: String,
    /// 规范类型文本（3.4）。
    pub ty: String,
    pub offset: u64,
    pub pos: Pos,
}

/// XIR 的版本（附录 A）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Version {
    #[default]
    V0_1,
    /// 可以等待的调用（第 13 节）。
    V0_2,
}

impl Version {
    pub fn text(self) -> &'static str {
        match self {
            Version::V0_1 => "0.1",
            Version::V0_2 => "0.2",
        }
    }

    pub fn from_text(s: &str) -> Option<Version> {
        match s {
            "0.1" => Some(Version::V0_1),
            "0.2" => Some(Version::V0_2),
            _ => None,
        }
    }
}

impl Unit {
    pub fn func(&self, name: &str) -> Option<&Func> {
        self.funcs.iter().find(|f| f.name == name)
    }

    pub fn iface(&self, name: &str) -> Option<&Iface> {
        self.ifaces.iter().find(|i| i.name == name)
    }

    /// `ty` 是不是标量：整数、小数、`Bool`，以及底层是它们的 `distinct`（7.4）。
    pub fn is_scalar(&self, ty: &str) -> bool {
        let mut t = ty;
        // 底层类型不会成环；写坏的单元里可能有，走够次数就停。
        for _ in 0..=self.types.len() {
            if matches!(t, "Bool" | "I8" | "I16" | "I32" | "I64" | "U8" | "U16" | "U32" | "U64" | "F32" | "F64") {
                return true;
            }
            match self.types.iter().find(|d| d.name == t).map(|d| &d.kind) {
                Some(TypeKind::Distinct { base }) => t = base,
                _ => return false,
            }
        }
        false
    }

    pub fn membrane(&self, name: &str) -> Option<&Membrane> {
        self.membranes.iter().find(|m| m.name == name)
    }

    pub fn type_decl(&self, name: &str) -> Option<&TypeDecl> {
        self.types.iter().find(|t| t.name == name)
    }

    /// `need` 的序号（6.1）。
    pub fn need_index(&self, key: &str) -> Option<usize> {
        self.strand.as_ref()?.needs.iter().position(|n| n.key == key)
    }

    pub fn give_index(&self, key: &str) -> Option<usize> {
        self.strand.as_ref()?.gives.iter().position(|g| g.key == key)
    }
}

// ---------------------------------------------------------------- 类型表

#[derive(Debug, Clone, PartialEq)]
pub struct TypeDecl {
    /// 规范类型文本（3.4），例如 `acme_canvas.Snapshot[acme_canvas.Gray8]`。
    pub name: String,
    pub kind: TypeKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TypeKind {
    Record { size: u64, align: u64, fields: Vec<FieldLayout> },
    Choice { size: u64, align: u64, variants: Vec<Variant> },
    Distinct { base: String },
}

/// 记录或分支里的一个字段：名字、规范类型文本、从值的开头算起的偏移。
#[derive(Debug, Clone, PartialEq)]
pub struct FieldLayout {
    pub name: String,
    pub ty: String,
    pub offset: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<FieldLayout>,
}

// ---------------------------------------------------------------- 接口与膜

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberKind {
    Fn,
    Act,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Iface {
    /// 全名，例如 `acme_canvas.Canvas`。
    pub name: String,
    pub major: u32,
    /// 能跨机器使用（remote.md）。只在 xir 0.2 里有；不影响 ABI 结构和指纹。
    pub remote: bool,
    pub members: Vec<IfaceMember>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IfaceMember {
    pub kind: MemberKind,
    pub name: String,
    /// 参数名和规范类型文本。
    pub params: Vec<(String, String)>,
    pub ret: String,
    pub pay: bool,
    pub fire: bool,
    pub commutes: bool,
    pub pos: Pos,
}

/// 接口 ABI 结构的一个字段（5.2）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbiField {
    pub name: String,
    pub ty: String,
    pub offset: usize,
    pub size: usize,
}

impl Iface {
    pub fn member(&self, name: &str) -> Option<&IfaceMember> {
        self.members.iter().find(|m| m.name == name)
    }

    pub fn member_index(&self, name: &str) -> Option<usize> {
        self.members.iter().position(|m| m.name == name)
    }

    /// 接口值的 ABI 结构（5.2）：`this`，然后每个 `fn` 成员一个字段、每个 `act` 成员两个字段。
    pub fn abi_fields(&self) -> Vec<AbiField> {
        let mut out = vec![("this".to_string(), "ptr".to_string())];
        for m in &self.members {
            let params = m.params.iter().map(|(n, t)| format!("{n}: {t}")).collect::<Vec<_>>().join(", ");
            match m.kind {
                MemberKind::Fn => {
                    let mut ty = format!("fn({params}) -> {}", m.ret);
                    match (m.pay, m.fire) {
                        (true, true) => ty.push_str(" uses pay, fire"),
                        (true, false) => ty.push_str(" uses pay"),
                        (false, true) => ty.push_str(" uses fire"),
                        (false, false) => {}
                    }
                    out.push((m.name.clone(), ty));
                }
                MemberKind::Act => {
                    let mut ty = format!("act({params}) -> {}", m.ret);
                    if m.commutes {
                        ty.push_str(" commutes");
                    }
                    out.push((m.name.clone(), ty));
                    let mut back: Vec<String> = m.params.iter().map(|(n, t)| format!("{n}: {t}")).collect();
                    if m.ret != "Unit" {
                        back.push(format!("result: {}", m.ret));
                    }
                    out.push((format!("{}.backward", m.name), format!("backward({})", back.join(", "))));
                }
            }
        }
        out.into_iter().enumerate().map(|(i, (name, ty))| AbiField { name, ty, offset: 8 * i, size: 8 }).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    WriteLayered,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Membrane {
    pub name: String,
    pub major: u32,
    /// `from shared "..."` 里的名字。
    pub source: String,
    pub fields: Vec<MembraneField>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MembraneField {
    pub name: String,
    pub ty: String,
    pub offset: u64,
    pub access: Access,
    pub pos: Pos,
}

impl Membrane {
    pub fn field(&self, name: &str) -> Option<&MembraneField> {
        self.fields.iter().find(|f| f.name == name)
    }

    pub fn field_index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name == name)
    }
}

// ---------------------------------------------------------------- 数据与外部函数

#[derive(Debug, Clone, PartialEq)]
pub struct Data {
    pub name: String,
    pub bytes: Vec<u8>,
    /// 写成字符串（而不是 `bytes "..."`）。只影响打印。
    pub text: bool,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Extern {
    pub name: String,
    pub params: Vec<MType>,
    pub rets: Vec<MType>,
    pub pos: Pos,
}

// ---------------------------------------------------------------- 线的头部

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Frame {
    pub size: u64,
    pub align: u64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Strand {
    pub name: String,
    pub version: u32,
    pub state: Frame,
    pub needs: Vec<Need>,
    pub gives: Vec<Give>,
    pub weave: Option<Step>,
    pub durings: Vec<During>,
    pub tools: Vec<Tool>,
    /// `act 键.成员`
    pub acts: Vec<KeyRef>,
    /// `write 键.字段`
    pub writes: Vec<KeyRef>,
    /// `stateless`：没有状态的线，多个激活可以同时执行（13.8，v0.2）。
    pub stateless: bool,
    /// `keep`：换线时交接的状态（6.3，v0.2）。
    pub keeps: Vec<Keep>,
    /// `migrate`：换线时把旧结构的 keep 换成现在的类型（6.3，v0.2）。
    pub migrates: Vec<Migrate>,
    /// `field`：字段在状态区里的位置，只有给 `x test` 编译时才写（6.3a，v0.2）。
    pub fields: Vec<StateField>,
    /// `net "模式"`：这根线得到的网络范围（6.4，v0.2）。没有就不能联网。
    pub nets: Vec<Net>,
    /// `key "名字"`：这根线可以用的、由宿主保管的 key（6.4，v0.2）。
    pub keys: Vec<Key>,
    /// `listen "地址" 键`：根包把这个端口接到这根线的 `give`（6.4，v0.2）。
    pub listens: Vec<Listen>,
    pub pos: Pos,
}

/// `net "模式"`（6.4）。
#[derive(Debug, Clone, PartialEq)]
pub struct Net {
    pub pattern: String,
    pub pos: Pos,
}

/// `key "名字"`（6.4）。
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub name: String,
    pub pos: Pos,
}

/// `listen "地址" 键`（6.4）。
#[derive(Debug, Clone, PartialEq)]
pub struct Listen {
    pub addr: String,
    /// 一个 `give` 的键，接口是 `std.net.Handler` @1。
    pub key: String,
    pub pos: Pos,
}

/// 入站请求交给的接口（net.md 第 4 节）。
pub const NET_HANDLER: &str = "std.net.Handler";

/// 宿主提供的 HTTP 客户端（net.md 第 2 节）。
pub const NET_HTTP: &str = "std.net.Http";

/// 宿主提供的边收边读的 HTTP 客户端（net.md 第 5 节）。
pub const NET_LIVE: &str = "std.net.Live";

/// 宿主提供的 WebSocket 客户端（net.md 第 6 节）。
pub const NET_SOCKET: &str = "std.net.Socket";

/// 是不是由宿主提供的、要网络范围的接口：`need` 了其中一个 @1 的线才有 `net`、`key` 行。
pub fn is_net_client(iface: &str) -> bool {
    matches!(iface, NET_HTTP | NET_LIVE | NET_SOCKET)
}

/// 检查 key 的名字（net.md 3.1）：1 到 64 个字符，只有小写字母、数字、`-`、`_`，第一个是字母或数字。错误时返回原因。
pub fn check_key_name(s: &str) -> Result<(), String> {
    if s.is_empty() {
        return Err("the name is empty".into());
    }
    if s.len() > 64 {
        return Err("a name has at most 64 characters".into());
    }
    if let Some(c) = s.chars().find(|c| !matches!(c, 'a'..='z' | '0'..='9' | '-' | '_')) {
        return Err(format!("the name contains `{}`, but only lowercase letters, digits, `-` and `_` are allowed", c.escape_debug()));
    }
    if s.starts_with(['-', '_']) {
        return Err("a name starts with a lowercase letter or a digit".into());
    }
    Ok(())
}

/// 检查 `net` 的模式（net.md 第 3 节）：`*`、`主机`、`主机:端口`、`*.域名`、`*.域名:端口`。错误时返回原因。
pub fn check_net_pattern(p: &str) -> Result<(), String> {
    if p == "*" {
        return Ok(());
    }
    let (host, port) = split_port(p)?;
    let host = host.strip_prefix("*.").unwrap_or(host);
    if host.contains('*') {
        return Err("`*` can only stand alone or at the start (`*.example.com`)".into());
    }
    check_host(host)?;
    if let Some(port) = port {
        check_port(port)?;
    }
    Ok(())
}

/// 检查 `listen` 的地址（net.md 第 4 节）：`主机:端口` 或 `:端口`。错误时返回原因。
pub fn check_listen_addr(a: &str) -> Result<(), String> {
    let (host, port) = split_port(a)?;
    let Some(port) = port else { return Err("it needs a port, such as `:8080`".into()) };
    if !host.is_empty() {
        check_host(host)?;
    }
    check_port(port)
}

/// 拆成主机和端口。`[::1]:80` 这种 IPv6 地址带方括号。
fn split_port(s: &str) -> Result<(&str, Option<&str>), String> {
    if s.is_empty() {
        return Err("it is empty".into());
    }
    if s.contains(['/', '?', '#', '@', ' ']) || s.contains("://") {
        return Err("write only the host and port, without a protocol or path".into());
    }
    if let Some(rest) = s.strip_prefix('[') {
        let Some(end) = rest.find(']') else { return Err("`[` has no matching `]`".into()) };
        let after = &rest[end + 1..];
        return match after.strip_prefix(':') {
            Some(port) => Ok((&s[..end + 2], Some(port))),
            None if after.is_empty() => Ok((s, None)),
            None => Err(format!("expected `:port` after `]`, found `{after}`")),
        };
    }
    Ok(match s.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (s, None),
    })
}

fn check_host(h: &str) -> Result<(), String> {
    if let Some(ip6) = h.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return if !ip6.is_empty() && ip6.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.') {
            Ok(())
        } else {
            Err(format!("`{h}` is not an IPv6 address"))
        };
    }
    if h.is_empty() {
        return Err("the host is missing".into());
    }
    for label in h.split('.') {
        if label.is_empty() || label.len() > 63 || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(format!("`{h}` is not a valid host name"));
        }
    }
    Ok(())
}

fn check_port(p: &str) -> Result<(), String> {
    match p.parse::<u32>() {
        Ok(n) if (1..=65535).contains(&n) && !p.starts_with('+') => Ok(()),
        _ => Err(format!("port `{p}` must be a whole number from 1 to 65535")),
    }
}

/// `keep 名字 "类型" at 偏移 flag 偏移 shape "结构" out @函数 in @函数`（6.3）。
#[derive(Debug, Clone, PartialEq)]
pub struct Keep {
    pub name: String,
    /// 规范类型文本（3.4）。
    pub ty: String,
    /// 值在状态区里的偏移。
    pub at: u64,
    /// 一个字节的标志在状态区里的偏移：非零表示这个 keep 已经有值。
    pub flag: u64,
    /// 结构文本（6.3）：两个版本的结构文本相同，值就可以原样交接。
    pub shape: String,
    /// 把值深复制出去的 `entry` 函数。
    pub out: String,
    /// 把值深复制进来的 `entry` 函数。
    pub inp: String,
    pub pos: Pos,
}

/// `field 名字 "类型" at 偏移`（6.3a）。
#[derive(Debug, Clone, PartialEq)]
pub struct StateField {
    pub name: String,
    pub ty: String,
    pub at: u64,
    pub pos: Pos,
}

/// `migrate 名字 shape "旧结构" @函数`（6.3）。
#[derive(Debug, Clone, PartialEq)]
pub struct Migrate {
    pub keep: String,
    pub shape: String,
    pub func: String,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Need {
    pub key: String,
    /// 接口或膜的全名。
    pub target: String,
    pub major: u32,
    pub membrane: bool,
    pub optional: bool,
    /// 对应所有写了 `many`、接口相同的提供方（7.9，v0.2）。
    pub many: bool,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Give {
    pub key: String,
    pub iface: String,
    pub major: u32,
    /// 只给写了 `many` 的依赖用，不占键名（7.9，v0.2）。
    pub many: bool,
    pub pos: Pos,
}

/// 织入体：状态机函数和它的帧。
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub func: String,
    pub frame: Frame,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct During {
    /// 依赖键的路径，从外到内。
    pub path: Vec<String>,
    pub func: String,
    pub frame: Frame,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: String,
    pub params: Vec<(String, String)>,
    pub ret: String,
    pub imp: ToolImpl,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToolImpl {
    Entry(String),
    Preview { draft: String, apply: String },
}

/// `键.名字`：依赖键加成员名或字段名。
#[derive(Debug, Clone, PartialEq)]
pub struct KeyRef {
    pub key: String,
    pub name: String,
    pub pos: Pos,
}

impl fmt::Display for KeyRef {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}", self.key, self.name)
    }
}

// ---------------------------------------------------------------- 函数

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FuncKind {
    #[default]
    Local,
    Entry,
    /// 只写了 `step`：织入体、`during` 体（v0.1）。
    Step,
    Branch,
    Thunk,
    /// `step` 后面写了用途或帧（v0.2，13.1），例如 `step call frame 48 align 8`。
    StepWith(StepSpec),
}

/// `step` 函数的用途和帧（13.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepSpec {
    pub purpose: StepUse,
    pub frame: Option<Frame>,
}

/// `step` 函数的用途（13.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepUse {
    /// 不写用途：织入体、`during` 体。
    Scope,
    /// `call`：宿主调用的入口（接口成员、工具、草稿、提交）。
    Call,
    /// `branch`：`together` 的分支。
    Branch,
    /// `body`：`pay` 的体，撤销、补偿、`after quiet` 的闭包。
    Body,
    /// `local`：只能被别的 `step` 函数直接 `call`。
    Local,
}

impl StepUse {
    /// 写在 `step` 后面的词；`Scope` 不写。
    pub fn word(self) -> Option<&'static str> {
        match self {
            StepUse::Scope => None,
            StepUse::Call => Some("call"),
            StepUse::Branch => Some("branch"),
            StepUse::Body => Some("body"),
            StepUse::Local => Some("local"),
        }
    }

    /// 帧至少多大（13.1）。
    pub fn min_frame(self) -> u64 {
        match self {
            StepUse::Scope | StepUse::Local => 4,
            StepUse::Call => 32,
            StepUse::Branch => 24,
            StepUse::Body => 16,
        }
    }

    /// 帧至少按多少对齐（13.1）。
    pub fn min_align(self) -> u64 {
        match self {
            StepUse::Scope | StepUse::Local => 4,
            _ => 8,
        }
    }
}

impl FuncKind {
    pub fn name(self) -> &'static str {
        match self {
            FuncKind::Local => "local",
            FuncKind::Entry => "entry",
            FuncKind::Step | FuncKind::StepWith(_) => "step",
            FuncKind::Branch => "branch",
            FuncKind::Thunk => "thunk",
        }
    }

    pub fn is_step(self) -> bool {
        matches!(self, FuncKind::Step | FuncKind::StepWith(_))
    }

    /// `step` 函数的用途；不是 `step` 函数时为 `None`。
    pub fn step_use(self) -> Option<StepUse> {
        match self {
            FuncKind::Step => Some(StepUse::Scope),
            FuncKind::StepWith(s) => Some(s.purpose),
            _ => None,
        }
    }

    /// 写在函数上的帧（13.1）。
    pub fn step_frame(self) -> Option<Frame> {
        match self {
            FuncKind::StepWith(s) => s.frame,
            _ => None,
        }
    }

    /// 固定的签名（8.2，不含隐含参数）。`local` 没有固定签名。
    pub fn signature(self) -> Option<(&'static [MType], &'static [MType])> {
        use MType::*;
        match self {
            FuncKind::Local => None,
            FuncKind::Entry => Some((&[Ptr, Ptr, Ptr], &[I32])),
            FuncKind::Step | FuncKind::StepWith(_) => Some((&[Ptr], &[I32])),
            FuncKind::Branch => Some((&[Ptr, I64], &[I32])),
            FuncKind::Thunk => Some((&[Ptr], &[I32])),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Func {
    pub name: String,
    pub params: Vec<MType>,
    pub rets: Vec<MType>,
    pub kind: FuncKind,
    /// 第一个块是入口，它的参数就是函数的参数。
    pub blocks: Vec<Block>,
    pub pos: Pos,
}

impl Func {
    pub fn block(&self, name: &str) -> Option<&Block> {
        self.blocks.iter().find(|b| b.name == name)
    }
}

/// SSA 值，文本里写成 `v` 加数字。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Value(pub u32);

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "v{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub name: String,
    pub params: Vec<(Value, MType)>,
    pub insts: Vec<Inst>,
    pub term: Term,
    pub pos: Pos,
    /// 终结指令的位置。
    pub term_pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Inst {
    pub results: Vec<Value>,
    pub op: Op,
    pub pos: Pos,
}

/// 指令（8.4）。
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Iconst { ty: MType, value: i128 },
    Fconst { ty: MType, value: f64 },
    Null,
    Data(String),
    Func(String),
    Slot { size: u64, align: u64 },
    /// 源码位置（13.12）：从这里到这一块里的下一个 `at`，指令都来自这个文件的这一行。没有别的作用。
    At { file: u32, line: u32 },
    Binary { op: BinaryOp, a: Value, b: Value },
    Unary { op: UnaryOp, a: Value },
    Convert { op: ConvertOp, to: MType, a: Value },
    Icmp { cond: IntCC, a: Value, b: Value },
    Fcmp { cond: FloatCC, a: Value, b: Value },
    Select { cond: Value, a: Value, b: Value },
    Load { ty: MType, ptr: Value, offset: i64 },
    Store { value: Value, ptr: Value, offset: i64 },
    Memcpy { dst: Value, src: Value, len: Value },
    Memset { dst: Value, byte: Value, len: Value },
    Memcmp { a: Value, b: Value, len: Value },
    Call { func: String, args: Vec<Value> },
    CallPtr { params: Vec<MType>, rets: Vec<MType>, callee: Value, args: Vec<Value> },
    Host(Host),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Iadd,
    Isub,
    Imul,
    IaddS,
    IsubS,
    ImulS,
    IaddU,
    IsubU,
    ImulU,
    Sdiv,
    Srem,
    Udiv,
    Urem,
    Band,
    Bor,
    Bxor,
    Ishl,
    Ushr,
    Sshr,
    Fadd,
    Fsub,
    Fmul,
    Fdiv,
    /// `ptr + i64`
    Padd,
    /// `ptr - ptr`，结果 `i64`
    Pdiff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    InegS,
    Bnot,
    Fneg,
    Fnearest,
    Ffloor,
    Fceil,
    Ftrunc,
    Fpromote,
    Fdemote,
    Ptoi,
    Itop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConvertOp {
    Sext,
    Uext,
    Itrunc,
    Stof,
    Utof,
    Ftos,
    Ftou,
    Bitcast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntCC {
    Eq,
    Ne,
    Slt,
    Sle,
    Sgt,
    Sge,
    Ult,
    Ule,
    Ugt,
    Uge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatCC {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// 宿主操作（第 7 节）。
#[derive(Debug, Clone, PartialEq)]
pub enum Host {
    State,
    OwnerStrand,
    OwnerCall,
    OwnerNew,
    OwnerFree { owner: Value },
    /// 循环每一轮的临时主人（7.1，v0.2）：进入以后，它就是这次激活的临时主人，直到离开。
    OwnerEnter,
    OwnerNext { owner: Value },
    OwnerLeave { owner: Value },
    /// `ptr` 开头的 `len` 字节要活得和 `owner` 一样久：属于比它晚进入的主人时另存一份，返回能用的地址。
    OwnerKeep { owner: Value, ptr: Value, len: Value },
    /// 新建一个主人，交给撤销账本：登记它以后的逆操作都执行完或者作废时释放。
    OwnerUndo,
    /// 从这里起，这次激活重新算作刚开始（concurrency.md 第 8 节）。
    Fresh,
    Alloc { owner: Value, size: Value, align: Value },
    Free { owner: Value, ptr: Value },
    Log { text: Value, len: Value },
    Report { text: Value, len: Value },
    Provide { key: String, value: Value },
    /// `cell`：v0.2 的 `step` 函数里写的等待格（13.4）；别处是 `None`。
    Call { target: KeyRef, args: Value, ret: Value, cell: Option<Value> },
    Act { target: KeyRef, args: Value, ret: Value, cell: Option<Value> },
    Undo { func: Value, env: Value },
    AfterQuiet { func: Value, env: Value },
    Trial,
    TrialOk { mark: Value },
    TrialUndo { mark: Value, cell: Option<Value> },
    /// `wait`：v0.2 的等待格写法 `snap, cell`（13.4、13.5），两个一起出现。
    Together { count: Value, limit: Value, func: Value, env: Value, wait: Option<(Value, Value)> },
    Pay { tokens: Value, nanos: Value, func: Value, env: Value, cell: Option<Value> },
    Sleep { nanos: Value, cell: Option<Value> },
    Timer { nanos: Value },
    FieldRead { target: KeyRef, dst: Value },
    FieldWrite { target: KeyRef, src: Value },
    /// 等膜的标量字段变得和 `old` 处的值不同，新的值写进 `dst`（7.4，v0.2）。
    FieldWait { target: KeyRef, old: Value, nanos: Value, dst: Value, cell: Option<Value> },
    /// `hold` 开始、结束（13.7）。
    Hold,
    HoldEnd,
    /// 遍历 `many` 的依赖（7.9，v0.2）：定下名单、取下一根线、松开名单，调用取到的那根线。
    Many { key: String },
    ManyNext,
    ManyEnd,
    ManyCall { target: KeyRef, who: Value, args: Value, ret: Value, cell: Option<Value> },
    /// 宿主的时钟（7.3，v0.2）：墙钟、单调时钟，都是纳秒。
    Now,
    Mono,
    /// 请求换掉自己、查询上次换线失败的原因（7.6，v0.2）。`why` 指向一个清零的 `String`。
    Reweave { path: Value, len: Value, why: Value },
    ReweaveError { why: Value },
    /// 换掉提供这几个依赖的线，等到换完（7.7，v0.2）。`paths` 是和键一样多的 `String`，`out` 是清零的 24 字节。
    /// 只有带等待格的写法。
    Replace { keys: Vec<String>, paths: Value, out: Value, cell: Value },
    /// 插入、拆出几根线，等到做完（7.8，v0.2）。`inserts` 一行一个：`true` 是插入，`false` 是拆出；`texts` 是一样多的 `String`，
    /// 依次是路径或者线的全名；`out` 同 `Replace`。只有带等待格的写法。
    Plug { inserts: Vec<bool>, texts: Value, out: Value, cell: Value },
    /// 这根线插入过、现在还在的线的全名，`List[String]`（7.8，v0.2）。
    Inserted,
    /// 测试用的宿主操作（14.2），只能写在测试单元里。`target` 是 `target` 块的名字（`t0`）。
    /// `host.weave tN [as 键], out`：写了键时，这根线唯一的 `give` 对别的线来说叫这个名字。
    TestWeave { target: String, key: Option<String>, out: Value, cell: Option<Value> },
    TestRemove { handle: Value, cell: Option<Value> },
    /// `host.tool tN.工具, h, args, ret`：`target.key` 是 `tN`，`target.name` 是工具。
    TestTool { target: KeyRef, handle: Value, args: Value, ret: Value, cell: Option<Value> },
    /// `host.serve tN.键.成员, h, args, ret`。
    TestServe { target: String, key: String, member: String, handle: Value, args: Value, ret: Value, cell: Option<Value> },
    TestToolJson { handle: Value, name: Value, args: Value, ret: Value, cell: Option<Value> },
    /// `host.draft tN.工具, h, args, ret, id`：只出草稿。`id` 处写入草稿的编号。
    TestDraft { target: KeyRef, handle: Value, args: Value, ret: Value, id: Value, cell: Option<Value> },
    /// `host.approve id, ret`：同意这份草稿并提交。
    TestApprove { id: Value, ret: Value, cell: Option<Value> },
    ExpectFail { id: u64, vals: Value },
}

impl Host {
    pub fn name(&self) -> &'static str {
        match self {
            Host::State => "host.state",
            Host::OwnerStrand => "host.owner_strand",
            Host::OwnerCall => "host.owner_call",
            Host::OwnerNew => "host.owner_new",
            Host::OwnerFree { .. } => "host.owner_free",
            Host::OwnerEnter => "host.owner_enter",
            Host::OwnerNext { .. } => "host.owner_next",
            Host::OwnerLeave { .. } => "host.owner_leave",
            Host::OwnerKeep { .. } => "host.owner_keep",
            Host::OwnerUndo => "host.owner_undo",
            Host::Fresh => "host.fresh",
            Host::Alloc { .. } => "host.alloc",
            Host::Free { .. } => "host.free",
            Host::Log { .. } => "host.log",
            Host::Report { .. } => "host.report",
            Host::Provide { .. } => "host.provide",
            Host::Call { .. } => "host.call",
            Host::Act { .. } => "host.act",
            Host::Undo { .. } => "host.undo",
            Host::AfterQuiet { .. } => "host.after_quiet",
            Host::Trial => "host.trial",
            Host::TrialOk { .. } => "host.trial_ok",
            Host::TrialUndo { .. } => "host.trial_undo",
            Host::Together { .. } => "host.together",
            Host::Pay { .. } => "host.pay",
            Host::Sleep { .. } => "host.sleep",
            Host::Timer { .. } => "host.timer",
            Host::FieldRead { .. } => "host.field_read",
            Host::FieldWrite { .. } => "host.field_write",
            Host::FieldWait { .. } => "host.field_wait",
            Host::Hold => "host.hold",
            Host::HoldEnd => "host.hold_end",
            Host::Many { .. } => "host.many",
            Host::ManyNext => "host.many_next",
            Host::ManyEnd => "host.many_end",
            Host::ManyCall { .. } => "host.many_call",
            Host::Now => "host.now",
            Host::Mono => "host.mono",
            Host::Reweave { .. } => "host.reweave",
            Host::ReweaveError { .. } => "host.reweave_error",
            Host::Replace { .. } => "host.replace",
            Host::Plug { .. } => "host.plug",
            Host::Inserted => "host.inserted",
            Host::TestWeave { .. } => "host.weave",
            Host::TestRemove { .. } => "host.remove",
            Host::TestTool { .. } => "host.tool",
            Host::TestServe { .. } => "host.serve",
            Host::TestToolJson { .. } => "host.tool_json",
            Host::TestDraft { .. } => "host.draft",
            Host::TestApprove { .. } => "host.approve",
            Host::ExpectFail { .. } => "host.expect_fail",
        }
    }

    /// 测试用的宿主操作（14.2）：只能写在测试单元里（X1014）。
    pub fn is_test_op(&self) -> bool {
        matches!(
            self,
            Host::TestWeave { .. }
                | Host::TestRemove { .. }
                | Host::TestTool { .. }
                | Host::TestServe { .. }
                | Host::TestToolJson { .. }
                | Host::TestDraft { .. }
                | Host::TestApprove { .. }
                | Host::ExpectFail { .. }
        )
    }

    /// 等待格（13.4）。
    pub fn cell(&self) -> Option<Value> {
        match self {
            Host::Call { cell, .. } | Host::Act { cell, .. } | Host::TrialUndo { cell, .. } | Host::Pay { cell, .. } | Host::Sleep { cell, .. } => *cell,
            Host::FieldWait { cell, .. }
            | Host::ManyCall { cell, .. }
            | Host::TestWeave { cell, .. }
            | Host::TestRemove { cell, .. }
            | Host::TestTool { cell, .. }
            | Host::TestServe { cell, .. }
            | Host::TestToolJson { cell, .. }
            | Host::TestDraft { cell, .. }
            | Host::TestApprove { cell, .. } => *cell,
            Host::Together { wait, .. } => wait.map(|(_, c)| c),
            Host::Replace { cell, .. } | Host::Plug { cell, .. } => Some(*cell),
            _ => None,
        }
    }

    /// 会等待、有等待格写法的操作（13.4）。
    pub fn can_wait(&self) -> bool {
        matches!(
            self,
            Host::Call { .. }
                | Host::Act { .. }
                | Host::TrialUndo { .. }
                | Host::Together { .. }
                | Host::Pay { .. }
                | Host::Sleep { .. }
                | Host::FieldWait { .. }
                | Host::ManyCall { .. }
                | Host::Replace { .. }
                | Host::Plug { .. }
                | Host::TestWeave { .. }
                | Host::TestRemove { .. }
                | Host::TestTool { .. }
                | Host::TestServe { .. }
                | Host::TestToolJson { .. }
                | Host::TestDraft { .. }
                | Host::TestApprove { .. }
        )
    }

    /// 值参数和它们应有的类型。
    pub fn operands(&self) -> Vec<(Value, MType)> {
        use MType::*;
        match self {
            Host::State | Host::OwnerStrand | Host::OwnerCall | Host::OwnerNew | Host::OwnerEnter | Host::OwnerUndo | Host::Fresh => vec![],
            Host::Trial | Host::Hold | Host::HoldEnd | Host::Now | Host::Mono | Host::Inserted => vec![],
            Host::Many { .. } | Host::ManyNext | Host::ManyEnd => vec![],
            Host::ManyCall { who, args, ret, cell, .. } => with_cell(vec![(*who, I64), (*args, Ptr), (*ret, Ptr)], *cell),
            Host::OwnerFree { owner } | Host::OwnerNext { owner } | Host::OwnerLeave { owner } => vec![(*owner, Ptr)],
            Host::OwnerKeep { owner, ptr, len } => vec![(*owner, Ptr), (*ptr, Ptr), (*len, I64)],
            Host::Alloc { owner, size, align } => vec![(*owner, Ptr), (*size, I64), (*align, I64)],
            Host::Free { owner, ptr } => vec![(*owner, Ptr), (*ptr, Ptr)],
            Host::Log { text, len } | Host::Report { text, len } => vec![(*text, Ptr), (*len, I64)],
            Host::Reweave { path, len, why } => vec![(*path, Ptr), (*len, I64), (*why, Ptr)],
            Host::ReweaveError { why } => vec![(*why, Ptr)],
            Host::Replace { paths, out, cell, .. } | Host::Plug { texts: paths, out, cell, .. } => vec![(*paths, Ptr), (*out, Ptr), (*cell, Ptr)],
            Host::Provide { value, .. } => vec![(*value, Ptr)],
            Host::Call { args, ret, cell, .. } | Host::Act { args, ret, cell, .. } => with_cell(vec![(*args, Ptr), (*ret, Ptr)], *cell),
            Host::Undo { func, env } | Host::AfterQuiet { func, env } => vec![(*func, Ptr), (*env, Ptr)],
            Host::TrialOk { mark } => vec![(*mark, I64)],
            Host::TrialUndo { mark, cell } => with_cell(vec![(*mark, I64)], *cell),
            Host::Together { count, limit, func, env, wait } => {
                let mut v = vec![(*count, I64), (*limit, I64), (*func, Ptr), (*env, Ptr)];
                if let Some((snap, cell)) = wait {
                    v.push((*snap, Ptr));
                    v.push((*cell, Ptr));
                }
                v
            }
            Host::Pay { tokens, nanos, func, env, cell } => with_cell(vec![(*tokens, I64), (*nanos, I64), (*func, Ptr), (*env, Ptr)], *cell),
            Host::Sleep { nanos, cell } => with_cell(vec![(*nanos, I64)], *cell),
            Host::Timer { nanos } => vec![(*nanos, I64)],
            Host::FieldRead { dst, .. } => vec![(*dst, Ptr)],
            Host::FieldWrite { src, .. } => vec![(*src, Ptr)],
            Host::FieldWait { old, nanos, dst, cell, .. } => with_cell(vec![(*old, Ptr), (*nanos, I64), (*dst, Ptr)], *cell),
            Host::TestWeave { out, cell, .. } => with_cell(vec![(*out, Ptr)], *cell),
            Host::TestRemove { handle, cell } => with_cell(vec![(*handle, I64)], *cell),
            Host::TestTool { handle, args, ret, cell, .. } | Host::TestServe { handle, args, ret, cell, .. } => {
                with_cell(vec![(*handle, I64), (*args, Ptr), (*ret, Ptr)], *cell)
            }
            Host::TestToolJson { handle, name, args, ret, cell } => with_cell(vec![(*handle, I64), (*name, Ptr), (*args, Ptr), (*ret, Ptr)], *cell),
            Host::TestDraft { handle, args, ret, id, cell, .. } => with_cell(vec![(*handle, I64), (*args, Ptr), (*ret, Ptr), (*id, Ptr)], *cell),
            Host::TestApprove { id, ret, cell } => with_cell(vec![(*id, I64), (*ret, Ptr)], *cell),
            Host::ExpectFail { vals, .. } => vec![(*vals, Ptr)],
        }
    }

    /// 结果的类型。
    pub fn results(&self) -> &'static [MType] {
        use MType::*;
        match self {
            Host::State | Host::OwnerStrand | Host::OwnerCall | Host::OwnerNew | Host::Alloc { .. } => &[Ptr],
            Host::OwnerEnter | Host::OwnerKeep { .. } | Host::OwnerUndo | Host::Inserted => &[Ptr],
            Host::Call { .. } | Host::Act { .. } | Host::Pay { .. } | Host::Sleep { .. } | Host::FieldWait { .. } => &[I32],
            Host::TestWeave { .. } | Host::TestRemove { .. } | Host::TestTool { .. } | Host::TestServe { .. } | Host::TestToolJson { .. } => &[I32],
            Host::TestDraft { .. } | Host::TestApprove { .. } => &[I32],
            Host::TrialUndo { cell: Some(_), .. } => &[I32],
            Host::Reweave { .. } | Host::ReweaveError { .. } | Host::Replace { .. } | Host::Plug { .. } => &[I32],
            Host::Trial | Host::Together { .. } | Host::Now | Host::Mono | Host::ManyNext => &[I64],
            Host::ManyCall { .. } => &[I32],
            _ => &[],
        }
    }

    /// 取消点（7.5）。
    pub fn is_cancel_point(&self) -> bool {
        matches!(
            self,
            Host::Call { .. }
                | Host::Act { .. }
                | Host::Together { .. }
                | Host::Pay { .. }
                | Host::Sleep { .. }
                | Host::FieldWait { .. }
                | Host::ManyCall { .. }
                | Host::Replace { .. }
                | Host::Plug { .. }
                | Host::TestWeave { .. }
                | Host::TestRemove { .. }
                | Host::TestTool { .. }
                | Host::TestServe { .. }
                | Host::TestToolJson { .. }
                | Host::TestDraft { .. }
                | Host::TestApprove { .. }
        )
    }
}

impl Host {
    /// 值参数，可以改写（降级把状态机里跨越等待的值换成从帧里读出的值时用）。
    pub fn operands_mut(&mut self) -> Vec<&mut Value> {
        match self {
            Host::State | Host::OwnerStrand | Host::OwnerCall | Host::OwnerNew | Host::OwnerEnter | Host::OwnerUndo | Host::Fresh => vec![],
            Host::Trial | Host::Hold | Host::HoldEnd | Host::Now | Host::Mono | Host::Inserted => vec![],
            Host::Many { .. } | Host::ManyNext | Host::ManyEnd => vec![],
            Host::ManyCall { who, args, ret, cell, .. } => {
                let mut v = vec![who, args, ret];
                v.extend(cell.as_mut());
                v
            }
            Host::OwnerFree { owner } | Host::OwnerNext { owner } | Host::OwnerLeave { owner } => vec![owner],
            Host::OwnerKeep { owner, ptr, len } => vec![owner, ptr, len],
            Host::Alloc { owner, size, align } => vec![owner, size, align],
            Host::Free { owner, ptr } => vec![owner, ptr],
            Host::Log { text, len } | Host::Report { text, len } => vec![text, len],
            Host::Reweave { path, len, why } => vec![path, len, why],
            Host::ReweaveError { why } => vec![why],
            Host::Replace { paths, out, cell, .. } | Host::Plug { texts: paths, out, cell, .. } => vec![paths, out, cell],
            Host::Provide { value, .. } => vec![value],
            Host::Call { args, ret, cell, .. } | Host::Act { args, ret, cell, .. } => {
                let mut v = vec![args, ret];
                v.extend(cell.as_mut());
                v
            }
            Host::Undo { func, env } | Host::AfterQuiet { func, env } => vec![func, env],
            Host::TrialOk { mark } => vec![mark],
            Host::TrialUndo { mark, cell } => {
                let mut v = vec![mark];
                v.extend(cell.as_mut());
                v
            }
            Host::Together { count, limit, func, env, wait } => {
                let mut v = vec![count, limit, func, env];
                if let Some((snap, cell)) = wait {
                    v.push(snap);
                    v.push(cell);
                }
                v
            }
            Host::Pay { tokens, nanos, func, env, cell } => {
                let mut v = vec![tokens, nanos, func, env];
                v.extend(cell.as_mut());
                v
            }
            Host::Sleep { nanos, cell } => {
                let mut v = vec![nanos];
                v.extend(cell.as_mut());
                v
            }
            Host::Timer { nanos } => vec![nanos],
            Host::FieldRead { dst, .. } => vec![dst],
            Host::FieldWrite { src, .. } => vec![src],
            Host::FieldWait { old, nanos, dst, cell, .. } => {
                let mut v = vec![old, nanos, dst];
                v.extend(cell.as_mut());
                v
            }
            Host::TestWeave { out, cell, .. } => {
                let mut v = vec![out];
                v.extend(cell.as_mut());
                v
            }
            Host::TestRemove { handle, cell } => {
                let mut v = vec![handle];
                v.extend(cell.as_mut());
                v
            }
            Host::TestTool { handle, args, ret, cell, .. } | Host::TestServe { handle, args, ret, cell, .. } => {
                let mut v = vec![handle, args, ret];
                v.extend(cell.as_mut());
                v
            }
            Host::TestToolJson { handle, name, args, ret, cell } => {
                let mut v = vec![handle, name, args, ret];
                v.extend(cell.as_mut());
                v
            }
            Host::TestDraft { handle, args, ret, id, cell, .. } => {
                let mut v = vec![handle, args, ret, id];
                v.extend(cell.as_mut());
                v
            }
            Host::TestApprove { id, ret, cell } => {
                let mut v = vec![id, ret];
                v.extend(cell.as_mut());
                v
            }
            Host::ExpectFail { vals, .. } => vec![vals],
        }
    }
}

impl Op {
    /// 值参数，可以改写。
    pub fn operands_mut(&mut self) -> Vec<&mut Value> {
        match self {
            Op::Iconst { .. } | Op::Fconst { .. } | Op::Null | Op::Data(_) | Op::Func(_) | Op::Slot { .. } | Op::At { .. } => vec![],
            Op::Binary { a, b, .. } | Op::Icmp { a, b, .. } | Op::Fcmp { a, b, .. } => vec![a, b],
            Op::Unary { a, .. } | Op::Convert { a, .. } => vec![a],
            Op::Select { cond, a, b } => vec![cond, a, b],
            Op::Load { ptr, .. } => vec![ptr],
            Op::Store { value, ptr, .. } => vec![value, ptr],
            Op::Memcpy { dst, src, len } => vec![dst, src, len],
            Op::Memset { dst, byte, len } => vec![dst, byte, len],
            Op::Memcmp { a, b, len } => vec![a, b, len],
            Op::Call { args, .. } => args.iter_mut().collect(),
            Op::CallPtr { callee, args, .. } => std::iter::once(callee).chain(args.iter_mut()).collect(),
            Op::Host(h) => h.operands_mut(),
        }
    }
}

fn with_cell(mut v: Vec<(Value, MType)>, cell: Option<Value>) -> Vec<(Value, MType)> {
    if let Some(c) = cell {
        v.push((c, MType::Ptr));
    }
    v
}

/// 跳转目标：块名和传给块参数的值。
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub block: String,
    pub args: Vec<Value>,
}

/// 终结指令（8.5）。
#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    Jump(Target),
    Brif { cond: Value, then: Target, other: Target },
    Switch { value: Value, default: Target, cases: Vec<(i128, Target)> },
    Return(Vec<Value>),
    Fail { text: Value, len: Value },
    Cancel,
}

impl Term {
    /// 值参数（包括传给块参数的值），可以改写。
    pub fn operands_mut(&mut self) -> Vec<&mut Value> {
        match self {
            Term::Jump(t) => t.args.iter_mut().collect(),
            Term::Brif { cond, then, other } => std::iter::once(cond).chain(then.args.iter_mut()).chain(other.args.iter_mut()).collect(),
            Term::Switch { value, default, cases } => {
                let mut v = vec![value];
                v.extend(default.args.iter_mut());
                for (_, t) in cases {
                    v.extend(t.args.iter_mut());
                }
                v
            }
            Term::Return(vs) => vs.iter_mut().collect(),
            Term::Fail { text, len } => vec![text, len],
            Term::Cancel => vec![],
        }
    }

    pub fn targets(&self) -> Vec<&Target> {
        match self {
            Term::Jump(t) => vec![t],
            Term::Brif { then, other, .. } => vec![then, other],
            Term::Switch { default, cases, .. } => std::iter::once(default).chain(cases.iter().map(|(_, t)| t)).collect(),
            Term::Return(_) | Term::Fail { .. } | Term::Cancel => vec![],
        }
    }
}
