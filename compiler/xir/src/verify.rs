//! 校验（第 10 节）：名字、引用、类型、个数、支配关系、布局、线的头部。

use std::collections::{HashMap, HashSet};

use x_syntax::Diag;

use crate::ir::*;
use crate::xtype::{self, LayoutErr, Layouts, XType};

/// 校验一个单元，返回按位置排好序的诊断。
pub fn verify(u: &Unit) -> Vec<Diag> {
    let mut v = Verifier { u, diags: Vec::new(), layouts: Layouts::new(&u.types) };
    v.unit();
    let mut seen = HashSet::new();
    let mut out: Vec<Diag> = v
        .diags
        .into_iter()
        .filter(|d| seen.insert((d.code, d.line, d.col, d.message.clone())))
        .collect();
    out.sort_by_key(|d| (d.line, d.col));
    out
}

/// 宿主从某个位置拿到的函数（13.1 的第二张表）。
#[derive(Clone, Copy, PartialEq)]
enum Want {
    /// 头部的 `weave`、`during`。
    Scope,
    /// 头部的 `tool`。
    Call,
    /// `host.together` 的 `f`。
    Branch,
    /// `host.pay`、`host.undo`、`host.after_quiet` 的 `f`。
    Body,
}

impl Want {
    fn accepts(self, k: FuncKind) -> bool {
        match (self, k.step_use()) {
            (Want::Scope, Some(StepUse::Scope)) | (Want::Call, Some(StepUse::Call)) | (Want::Branch, Some(StepUse::Branch)) | (Want::Body, Some(StepUse::Body)) => true,
            (Want::Call, None) => k == FuncKind::Entry,
            (Want::Branch, None) => k == FuncKind::Branch,
            (Want::Body, None) => k == FuncKind::Thunk,
            _ => false,
        }
    }

    fn text(self, v: Version) -> &'static str {
        let new = v >= Version::V0_2;
        match self {
            Want::Scope => "step",
            Want::Call if new => "entry 或 step call",
            Want::Call => "entry",
            Want::Branch if new => "branch 或 step branch",
            Want::Branch => "branch",
            Want::Body if new => "thunk 或 step body",
            Want::Body => "thunk",
        }
    }
}

/// 函数的种类连同 `step` 的用途，例如 `step call`。
fn kind_text(k: FuncKind) -> String {
    match k.step_use().and_then(StepUse::word) {
        Some(w) => format!("step {w}"),
        None => k.name().to_string(),
    }
}

fn valid_align(a: u64) -> bool {
    (1..=4096).contains(&a) && a.is_power_of_two()
}

fn sig(ts: &[MType]) -> String {
    ts.iter().map(|t| t.name()).collect::<Vec<_>>().join(", ")
}

struct Verifier<'a> {
    u: &'a Unit,
    diags: Vec<Diag>,
    layouts: Layouts<'a>,
}

impl<'a> Verifier<'a> {
    fn err(&mut self, code: &'static str, pos: Pos, msg: impl Into<String>) {
        self.diags.push(Diag::new(code, pos.line, pos.col, msg));
    }

    fn err_hint(&mut self, code: &'static str, pos: Pos, msg: impl Into<String>, hint: impl Into<String>) {
        self.diags.push(Diag::new(code, pos.line, pos.col, msg).hint(hint));
    }

    fn unit(&mut self) {
        let u = self.u;
        let mut types = HashSet::new();
        for t in &u.types {
            if !types.insert(t.name.as_str()) {
                self.err("X1002", t.pos, format!("类型 `{}` 重复", t.name));
            }
        }
        let mut ifaces = HashSet::new();
        for i in &u.ifaces {
            if !ifaces.insert(i.name.as_str()) {
                self.err("X1002", i.pos, format!("接口 `{}` 重复", i.name));
            }
        }
        let mut membranes = HashSet::new();
        for m in &u.membranes {
            if !membranes.insert(m.name.as_str()) {
                self.err("X1002", m.pos, format!("膜 `{}` 重复", m.name));
            }
        }
        // 函数和数据共用一个名字空间（镜像里的符号）。
        let mut syms = HashSet::new();
        let all = u.data.iter().map(|d| (&d.name, d.pos)).chain(u.externs.iter().map(|e| (&e.name, e.pos))).chain(u.funcs.iter().map(|f| (&f.name, f.pos)));
        for (name, pos) in all {
            if !syms.insert(name.as_str()) {
                self.err("X1002", pos, format!("`@{name}` 重复：函数和数据共用一个名字空间"));
            }
        }
        self.type_table();
        for i in &u.ifaces {
            self.iface(i);
        }
        for m in &u.membranes {
            self.membrane(m);
        }
        self.strand();
        self.test_unit();
        for f in &u.funcs {
            FnCheck::new(self, f).run();
        }
    }

    /// 测试单元的头部（14.1、14.4）。
    fn test_unit(&mut self) {
        let u = self.u;
        if !u.test {
            let first = u.targets.first().map(|t| t.pos).or(u.tests.first().map(|t| t.pos)).or(u.expects.first().map(|e| e.pos));
            if let Some(pos) = first {
                self.err("X1011", pos, "只有测试单元（`unit ... test`）能写 target、test、expect（14.1）");
            }
            return;
        }
        if u.version < Version::V0_2 {
            self.err("X1013", Pos { line: 2, col: 1 }, "测试单元要 xir 0.2（第 14 节）");
        }
        let mut names = HashSet::new();
        for t in &u.targets {
            if !names.insert(t.name.as_str()) {
                self.err("X1011", t.pos, format!("target `{}` 重复", t.name));
            }
            let mut tools = HashSet::new();
            for tool in &t.tools {
                if !tools.insert(tool.name.as_str()) {
                    self.err("X1011", tool.pos, format!("target `{}` 里工具 `{}` 重复", t.name, tool.name));
                }
                for (_, ty) in &tool.params {
                    self.type_text(ty, tool.pos);
                }
                self.type_text(&tool.ret, tool.pos);
            }
            let mut keys = HashSet::new();
            for g in &t.gives {
                if !keys.insert(g.key.as_str()) {
                    self.err("X1011", g.pos, format!("target `{}` 里 give 键 `{}` 重复", t.name, g.key));
                }
                match u.iface(&g.iface) {
                    None => self.err("X1003", g.pos, format!("单元里没有声明接口 `{}`", g.iface)),
                    Some(i) if i.major != g.major => {
                        self.err("X1011", g.pos, format!("`give {}` 写的是 @{}，单元里声明的是 @{}", g.key, g.major, i.major))
                    }
                    Some(_) => {}
                }
            }
        }
        for t in &u.tests {
            if let Some(f) = self.func_ref(&t.func, t.pos, Want::Call) {
                if f.kind == FuncKind::Entry {
                    self.err("X1008", t.pos, format!("测试 `{}` 的函数要是 step call 函数，`@{}` 是 entry 函数", t.desc, t.func));
                }
            }
        }
        for (i, e) in u.expects.iter().enumerate() {
            if e.id != i as u64 {
                self.err("X1011", e.pos, format!("expect 的编号应从 0 连续，这里应为 {i}，写的是 {}", e.id));
            }
            let mut seen = HashSet::new();
            for s in &e.shows {
                if !seen.insert(s.source.as_str()) {
                    self.err("X1011", s.pos, format!("expect {} 里 `{}` 显示了两次", e.id, s.source));
                }
                self.type_text(&s.ty, s.pos);
                let Ok(t) = xtype::parse(&s.ty) else { continue };
                if let Ok(l) = self.layouts.of(&t) {
                    if l.align > 0 && !s.offset.is_multiple_of(l.align) {
                        self.err("X1010", s.pos, format!("`{}` 是 `{}`，偏移 {} 不是对齐 {} 的整数倍", s.source, s.ty, s.offset, l.align));
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ 类型

    /// 读类型文本并检查是不是规范写法（3.4）。
    fn type_syntax(&mut self, text: &str, pos: Pos) -> Option<XType> {
        let t = match xtype::parse(text) {
            Ok(t) => t,
            Err(m) => {
                self.err("X1001", pos, format!("类型 `{text}` 写错了：{m}"));
                return None;
            }
        };
        let c = match xtype::canonical(&t) {
            Ok(c) => c,
            Err(m) => {
                self.err("X1001", pos, format!("类型 `{text}` 写错了：{m}"));
                return None;
            }
        };
        let canon = c.to_string();
        if canon != text {
            self.err_hint("X1001", pos, format!("类型 `{text}` 不是规范写法"), format!("应写成 `{canon}`（3.4）"));
        }
        Some(c)
    }

    /// 签名里的类型：规范写法，用到的自己定义的类型都在类型表里，能算出布局。
    fn type_text(&mut self, text: &str, pos: Pos) {
        let Some(t) = self.type_syntax(text, pos) else { return };
        let mut users = Vec::new();
        xtype::user_types(&t, &mut users);
        let mut missing = false;
        for n in users {
            if self.u.type_decl(&n).is_none() {
                missing = true;
                self.err_hint("X1010", pos, format!("类型表里没有 `{n}`"), "签名用到的自己定义的类型都要在类型表里写出布局（3.5）");
            }
        }
        if !missing {
            match self.layouts.of(&t) {
                Ok(_) | Err(LayoutErr::Missing(_)) => {}
                Err(e) => self.err("X1010", pos, e.to_string()),
            }
        }
    }

    fn type_table(&mut self) {
        let u = self.u;
        for t in &u.types {
            let Some(parsed) = self.type_syntax(&t.name, t.pos) else { continue };
            match &parsed {
                XType::Union(_) => {
                    self.err("X1001", t.pos, "类型表里的名字不能是并集");
                    continue;
                }
                XType::Named { name, .. } => {
                    if xtype::is_builtin(name) {
                        self.err("X1010", t.pos, format!("`{name}` 是内置类型，不能写进类型表"));
                        continue;
                    }
                    if !name.contains('.') {
                        self.err_hint("X1001", t.pos, format!("`{name}` 不是全名"), "自己定义的类型写成模块全名加 `.` 加类型名（3.4）");
                    }
                }
            }
            let dup_fields = |fs: &[FieldLayout]| -> Vec<String> {
                let mut seen = HashSet::new();
                fs.iter().filter(|f| !seen.insert(f.name.as_str())).map(|f| f.name.clone()).collect()
            };
            match &t.kind {
                TypeKind::Distinct { base } => self.type_text(base, t.pos),
                TypeKind::Record { fields, .. } => {
                    for d in dup_fields(fields) {
                        self.err("X1002", t.pos, format!("`{}` 的字段 `{d}` 重复", t.name));
                    }
                    for f in fields {
                        self.type_text(&f.ty, t.pos);
                    }
                }
                TypeKind::Choice { variants, .. } => {
                    let mut seen = HashSet::new();
                    for v in variants {
                        if !seen.insert(v.name.as_str()) {
                            self.err("X1002", t.pos, format!("`{}` 的分支 `{}` 重复", t.name, v.name));
                        }
                        for d in dup_fields(&v.fields) {
                            self.err("X1002", t.pos, format!("`{}` 的分支 `{}` 的字段 `{d}` 重复", t.name, v.name));
                        }
                        for f in &v.fields {
                            self.type_text(&f.ty, t.pos);
                        }
                    }
                }
            }
            let (layout, offs) = match self.layouts.expected_offsets(t) {
                Ok(x) => x,
                Err(LayoutErr::Missing(_)) => continue,
                Err(e) => {
                    self.err("X1010", t.pos, e.to_string());
                    continue;
                }
            };
            let (size, align, groups): (u64, u64, Vec<(&str, &[FieldLayout])>) = match &t.kind {
                TypeKind::Distinct { .. } => continue,
                TypeKind::Record { size, align, fields } => (*size, *align, vec![("", fields.as_slice())]),
                TypeKind::Choice { size, align, variants } => {
                    (*size, *align, variants.iter().map(|v| (v.name.as_str(), v.fields.as_slice())).collect())
                }
            };
            if size != layout.size || align != layout.align {
                self.err(
                    "X1010",
                    t.pos,
                    format!("`{}` 写的是 size {size} align {align}，按第 3 节算出的是 size {} align {}", t.name, layout.size, layout.align),
                );
            }
            for ((vname, fields), want) in groups.iter().zip(offs.iter()) {
                for (f, w) in fields.iter().zip(want.iter()) {
                    if f.offset != *w {
                        let place = if vname.is_empty() { format!("字段 `{}`", f.name) } else { format!("分支 `{vname}` 的字段 `{}`", f.name) };
                        self.err("X1010", t.pos, format!("`{}` 的{place} 写在 @{}，按第 3 节应在 @{w}", t.name, f.offset));
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ 接口与膜

    fn params(&mut self, ps: &[(String, String)], pos: Pos, owner: &str) {
        let mut seen = HashSet::new();
        for (n, t) in ps {
            if !seen.insert(n.as_str()) {
                self.err("X1002", pos, format!("{owner}的参数 `{n}` 重复"));
            }
            self.type_text(t, pos);
        }
    }

    fn iface(&mut self, i: &'a Iface) {
        let mut seen = HashSet::new();
        for m in &i.members {
            if !seen.insert(m.name.as_str()) {
                self.err("X1002", m.pos, format!("接口 `{}` 的成员 `{}` 重复", i.name, m.name));
            }
            self.params(&m.params, m.pos, &format!("成员 `{}` ", m.name));
            self.type_text(&m.ret, m.pos);
        }
        if i.remote {
            if self.u.version == Version::V0_1 {
                self.err("X1013", i.pos, "`remote` 要 xir 0.2（5.1）");
            }
            if let Err((pos, m)) = crate::wire::check(i, &self.u.types) {
                self.err_hint("X1015", pos, m, "remote.md 第 2、7 节");
            }
        }
    }

    fn membrane(&mut self, m: &'a Membrane) {
        if m.source.is_empty() {
            self.err("X1001", m.pos, format!("膜 `{}` 缺少 `from shared \"名字\"`", m.name));
        }
        let mut seen = HashSet::new();
        let mut spans: Vec<(u64, u64, &str)> = Vec::new();
        for f in &m.fields {
            if !seen.insert(f.name.as_str()) {
                self.err("X1002", f.pos, format!("膜 `{}` 的字段 `{}` 重复", m.name, f.name));
            }
            self.type_text(&f.ty, f.pos);
            // 共享内存里的字段（5.3）：平铺的类型、按对齐放、互不重叠。
            let Ok(t) = xtype::parse(&f.ty) else { continue };
            if let Err(why) = self.shm(&t, 0) {
                self.err_hint("X1010", f.pos, format!("膜字段 `{}` 不能放进共享内存：{why}", f.name), "只能是 Bool、整数、F32、F64，底层是它们的 distinct，以及字段都是这些类型的 record（5.3）");
                continue;
            }
            let Ok(l) = self.layouts.of(&t) else { continue };
            if f.offset % l.align != 0 {
                self.err("X1010", f.pos, format!("膜字段 `{}` 的偏移 {:#x} 不是对齐 {} 的整数倍", f.name, f.offset, l.align));
                continue;
            }
            let end = f.offset.saturating_add(l.size);
            if let Some(&(_, _, other)) = spans.iter().find(|(a, b, _)| f.offset < *b && *a < end && l.size > 0) {
                self.err("X1010", f.pos, format!("膜字段 `{}` 和 `{other}` 重叠", f.name));
                continue;
            }
            spans.push((f.offset, end, f.name.as_str()));
        }
    }

    /// 能不能放进共享内存：没有指针、没有标签，别的语言能按字节读写。
    fn shm(&self, t: &XType, depth: u32) -> Result<(), String> {
        let XType::Named { name, .. } = t else { return Err(format!("`{t}` 不是共享内存支持的类型")) };
        if matches!(name.as_str(), "Bool" | "I8" | "I16" | "I32" | "I64" | "U8" | "U16" | "U32" | "U64" | "F32" | "F64") {
            return Ok(());
        }
        let text = t.to_string();
        match self.u.type_decl(&text).map(|d| &d.kind) {
            _ if depth > 64 => Ok(()),
            Some(TypeKind::Distinct { base }) => match xtype::parse(base) {
                Ok(b) => self.shm(&b, depth + 1),
                Err(_) => Ok(()),
            },
            Some(TypeKind::Record { fields, .. }) => {
                for fl in fields {
                    if let Ok(ft) = xtype::parse(&fl.ty) {
                        self.shm(&ft, depth + 1).map_err(|why| format!("`{text}` 的字段 `{}`：{why}", fl.name))?;
                    }
                }
                Ok(())
            }
            Some(TypeKind::Choice { .. }) => Err(format!("`{text}` 是带标签的值")),
            None if xtype::is_builtin(name) => Err(format!("`{text}` 不是共享内存支持的类型")),
            None => Ok(()),
        }
    }

    // ------------------------------------------------------------ 线的头部

    /// `net`、`key`、`listen` 行（6.4，v0.2；net.md 第 3、4 节）。
    fn net_lines(&mut self, u: &Unit, s: &Strand) {
        let old = u.version < Version::V0_2;
        for n in &s.nets {
            if old {
                self.err("X1013", n.pos, "`net` 要 xir 0.2（6.4）");
            } else if let Err(why) = check_net_pattern(&n.pattern) {
                self.err("X1011", n.pos, format!("网络范围 `{}` 写错了：{why}", n.pattern));
            }
        }
        let client = s.needs.iter().any(|n| !n.membrane && is_net_client(&n.target) && n.major == 1);
        let mut keys = HashSet::new();
        for k in &s.keys {
            if old {
                self.err("X1013", k.pos, "`key` 要 xir 0.2（6.4）");
                continue;
            }
            if let Err(why) = check_key_name(&k.name) {
                self.err("X1011", k.pos, format!("key 的名字 `{}` 写错了：{why}", k.name.escape_debug()));
            }
            if !keys.insert(k.name.as_str()) {
                self.err("X1011", k.pos, format!("key `{}` 写了两次", k.name.escape_debug()));
            }
            if !client {
                self.err("X1011", k.pos, format!("`key` 只能用在 need 了 `{NET_HTTP}`、`{NET_LIVE}` 或 `{NET_SOCKET}` @1 的线上"));
            }
        }
        let mut addrs = HashSet::new();
        for l in &s.listens {
            if old {
                self.err("X1013", l.pos, "`listen` 要 xir 0.2（6.4）");
                continue;
            }
            if let Err(why) = check_listen_addr(&l.addr) {
                self.err("X1011", l.pos, format!("监听地址 `{}` 写错了：{why}", l.addr));
            }
            if !addrs.insert(l.addr.as_str()) {
                self.err("X1011", l.pos, format!("监听地址 `{}` 写了两次", l.addr));
            }
            match s.gives.iter().find(|g| g.key == l.key) {
                None => self.err("X1011", l.pos, format!("`listen` 的 `{}` 不是这根线 give 的键", l.key)),
                Some(g) if g.iface != NET_HANDLER || g.major != 1 => self.err(
                    "X1011",
                    l.pos,
                    format!("`listen` 要接到 `{NET_HANDLER}` @1 上，`{}` 给的是 `{}` @{}", l.key, g.iface, g.major),
                ),
                Some(_) => {}
            }
        }
    }

    fn frame(&mut self, f: Frame, pos: Pos, what: &str, min: u64) {
        if !valid_align(f.align) {
            self.err("X1010", pos, format!("{what}的对齐 {} 无效：应为 1 到 4096 之间的 2 的幂", f.align));
        } else if !f.size.is_multiple_of(f.align) {
            self.err("X1010", pos, format!("{what}的大小 {} 不是对齐 {} 的整数倍", f.size, f.align));
        }
        if f.size < min {
            self.err("X1010", pos, format!("{what}至少要 {min} 字节：偏移 0 处是 i32 恢复点编号（8.3）"));
        }
    }

    /// 线的头部引用的函数：要存在，种类和用途要对（13.1）。
    fn func_ref(&mut self, name: &str, pos: Pos, want: Want) -> Option<&'a Func> {
        let u = self.u;
        let want_text = want.text(u.version);
        match u.func(name) {
            Some(f) if !want.accepts(f.kind) => {
                self.err("X1008", pos, format!("`@{name}` 应为 {want_text} 函数，这里是 {} 函数", kind_text(f.kind)));
                None
            }
            Some(f) => Some(f),
            None if u.externs.iter().any(|e| e.name == name) => {
                self.err("X1008", pos, format!("`@{name}` 是外部函数，这里要 {want_text} 函数"));
                None
            }
            None => {
                self.err("X1003", pos, format!("没有函数 `@{name}`"));
                None
            }
        }
    }

    /// 织入体、`during` 体：函数上也写了帧时，要和头部写的相同（13.1）。
    fn scope_ref(&mut self, name: &str, pos: Pos, frame: Frame, what: &str) {
        if let Some(fr) = self.func_ref(name, pos, Want::Scope).and_then(|f| f.kind.step_frame()) {
            if fr != frame {
                self.err(
                    "X1010",
                    pos,
                    format!("{what}的帧写的是 frame {} align {}，`@{name}` 上写的是 frame {} align {}", frame.size, frame.align, fr.size, fr.align),
                );
            }
        }
    }

    fn strand(&mut self) {
        let u = self.u;
        let s = match (&u.strand, u.library || u.test) {
            (Some(s), false) => s,
            (None, true) => return,
            (None, false) => {
                self.err("X1011", Pos { line: 1, col: 1 }, "单元缺少线的头部 `strand`");
                return;
            }
            (Some(s), true) => {
                let what = if u.test { "测试单元（`unit ... test`）" } else { "库单元（`unit ... library`）" };
                self.err("X1011", s.pos, format!("{what}不能有线的头部"));
                return;
            }
        };
        if s.name != u.name {
            self.err("X1011", s.pos, format!("线的名字 `{}` 与单元名 `{}` 不同", s.name, u.name));
        }
        self.frame(s.state, s.pos, "状态区", 0);
        if s.stateless {
            if u.version < Version::V0_2 {
                self.err("X1013", s.pos, "`stateless` 要 xir 0.2（13.8）");
            } else if s.state.size != 0 {
                self.err("X1011", s.pos, format!("写了 `stateless`，状态区的大小却是 {}，应为 0（13.8）", s.state.size));
            }
        }
        let mut keys: HashSet<&str> = HashSet::new();
        for n in &s.needs {
            if !keys.insert(n.key.as_str()) {
                self.err("X1011", n.pos, format!("依赖键 `{}` 重复", n.key));
            }
            let major = if n.membrane {
                u.membrane(&n.target).map(|m| m.major).ok_or("膜")
            } else {
                u.iface(&n.target).map(|i| i.major).ok_or("接口")
            };
            match major {
                Err(what) => self.err("X1003", n.pos, format!("单元里没有声明{what} `{}`", n.target)),
                Ok(_) if n.many && u.version < Version::V0_2 => self.err("X1013", n.pos, "`many` 要 xir 0.2（7.9）"),
                Ok(_) if n.many && (n.optional || n.membrane) => {
                    self.err("X1011", n.pos, format!("`need {}` 写了 many：不能是膜，也不和 optional 一起写（7.9）", n.key));
                }
                Ok(m) if m != n.major => {
                    self.err("X1011", n.pos, format!("`need {}` 要的是 @{}，单元里声明的是 @{m}", n.key, n.major))
                }
                Ok(_) => {}
            }
        }
        for g in &s.gives {
            if !keys.insert(g.key.as_str()) {
                self.err("X1011", g.pos, format!("依赖键 `{}` 重复", g.key));
            }
            match u.iface(&g.iface) {
                None => self.err("X1003", g.pos, format!("单元里没有声明接口 `{}`", g.iface)),
                Some(_) if g.many && u.version < Version::V0_2 => self.err("X1013", g.pos, "`many` 要 xir 0.2（7.9）"),
                Some(i) if i.major != g.major => {
                    self.err("X1011", g.pos, format!("`give {}` 写的是 @{}，单元里声明的是 @{}", g.key, g.major, i.major))
                }
                Some(_) => {}
            }
        }
        self.net_lines(u, s);
        match &s.weave {
            None => self.err("X1011", s.pos, "线的头部缺少 `weave`"),
            Some(w) => {
                self.scope_ref(&w.func, w.pos, w.frame, "织入体");
                self.frame(w.frame, w.pos, "织入体的帧", 4);
            }
        }
        let mut paths = HashSet::new();
        for d in &s.durings {
            let mut seen = HashSet::new();
            for k in &d.path {
                if !seen.insert(k.as_str()) {
                    self.err("X1011", d.pos, format!("`during` 的路径里 `{k}` 出现了两次"));
                }
                if !s.needs.iter().any(|n| &n.key == k) {
                    self.err("X1011", d.pos, format!("`during` 的路径里的 `{k}` 不是 need 的依赖键"));
                }
                if s.needs.iter().any(|n| &n.key == k && n.many) {
                    self.err("X1011", d.pos, format!("`during` 的路径里的 `{k}` 写了 many，没有单独的来去（7.9）"));
                }
            }
            if !paths.insert(d.path.clone()) {
                self.err("X1011", d.pos, format!("`during {}` 重复", d.path.join(" ")));
            }
            self.scope_ref(&d.func, d.pos, d.frame, "during 体");
            self.frame(d.frame, d.pos, "during 体的帧", 4);
        }
        let mut tools = HashSet::new();
        for t in &s.tools {
            if !tools.insert(t.name.as_str()) {
                self.err("X1002", t.pos, format!("工具 `{}` 重复", t.name));
            }
            self.params(&t.params, t.pos, &format!("工具 `{}` ", t.name));
            self.type_text(&t.ret, t.pos);
            let preview = matches!(xtype::parse(&t.ret), Ok(XType::Named { ref name, .. }) if name == "Preview");
            match &t.imp {
                ToolImpl::Entry(f) => {
                    if preview {
                        self.err("X1011", t.pos, format!("工具 `{}` 返回 Preview[T]，要写 `draft @函数 apply @函数`", t.name));
                    }
                    self.func_ref(f, t.pos, Want::Call);
                }
                ToolImpl::Preview { draft, apply } => {
                    if !preview {
                        self.err("X1011", t.pos, format!("工具 `{}` 写了 draft 和 apply，返回类型要是 Preview[T]", t.name));
                    }
                    self.func_ref(draft, t.pos, Want::Call);
                    self.func_ref(apply, t.pos, Want::Call);
                }
            }
        }
        let mut acts = HashSet::new();
        for a in &s.acts {
            if !acts.insert((a.key.as_str(), a.name.as_str())) {
                self.err("X1011", a.pos, format!("`act {a}` 重复"));
            }
            if let Some(m) = self.member(a, a.pos) {
                if m.kind != MemberKind::Act {
                    self.err("X1011", a.pos, format!("`{a}` 是 fn 成员，线的头部的 `act` 只列 act 成员"));
                }
            }
        }
        let mut writes = HashSet::new();
        for w in &s.writes {
            if !writes.insert((w.key.as_str(), w.name.as_str())) {
                self.err("X1011", w.pos, format!("`write {w}` 重复"));
            }
            if let Some(f) = self.field(w, w.pos) {
                if f.access == Access::Read {
                    self.err("X1011", w.pos, format!("膜字段 `{w}` 是只读的"));
                }
            }
        }
        self.keeps(s);
        self.fields(s);
    }

    /// 字段表（6.3a）。
    fn fields(&mut self, s: &'a Strand) {
        if !s.fields.is_empty() && self.u.version < Version::V0_2 {
            self.err("X1013", s.pos, "`field` 要 xir 0.2（6.3a）");
            return;
        }
        let mut names = HashSet::new();
        for f in &s.fields {
            if !names.insert(f.name.as_str()) {
                self.err("X1011", f.pos, format!("field `{}` 重复", f.name));
            }
            self.type_text(&f.ty, f.pos);
            let Some(Ok(l)) = self.type_syntax(&f.ty, f.pos).map(|t| self.layouts.of(&t)) else { continue };
            if f.at % l.align != 0 || f.at + l.size > s.state.size {
                self.err("X1010", f.pos, format!("field `{}` 在 {}，大小 {}、对齐 {}，不在状态区里或者没有对齐", f.name, f.at, l.size, l.align));
            }
        }
    }

    /// keep 表和 migrate 表（6.3）。
    fn keeps(&mut self, s: &'a Strand) {
        let u = self.u;
        if (!s.keeps.is_empty() || !s.migrates.is_empty()) && u.version < Version::V0_2 {
            self.err("X1013", s.pos, "`keep`、`migrate` 要 xir 0.2（6.3）");
            return;
        }
        let mut names = HashSet::new();
        let mut flags = HashSet::new();
        for k in &s.keeps {
            if !names.insert(k.name.as_str()) {
                self.err("X1011", k.pos, format!("keep `{}` 重复", k.name));
            }
            self.type_text(&k.ty, k.pos);
            if let Some(t) = self.type_syntax(&k.ty, k.pos) {
                if let Ok(l) = self.layouts.of(&t) {
                    if k.at % l.align != 0 || k.at + l.size > s.state.size {
                        self.err("X1010", k.pos, format!("keep `{}` 在 {}，大小 {}、对齐 {}，不在状态区里或者没有对齐", k.name, k.at, l.size, l.align));
                    } else if k.flag >= k.at && k.flag < k.at + l.size {
                        self.err("X1010", k.pos, format!("keep `{}` 的标志和值重叠", k.name));
                    }
                }
            }
            if k.flag >= s.state.size {
                self.err("X1010", k.pos, format!("keep `{}` 的标志在 {}，超出了状态区", k.name, k.flag));
            }
            if !flags.insert(k.flag) {
                self.err("X1010", k.pos, format!("keep `{}` 的标志和别的 keep 的标志重叠", k.name));
            }
            if k.shape.is_empty() {
                self.err("X1011", k.pos, format!("keep `{}` 的结构文本是空的", k.name));
            }
            self.entry_ref(&k.out, k.pos);
            self.entry_ref(&k.inp, k.pos);
        }
        let mut seen = HashSet::new();
        for m in &s.migrates {
            match s.keeps.iter().find(|k| k.name == m.keep) {
                None => self.err("X1011", m.pos, format!("`migrate {}` 没有对应的 keep", m.keep)),
                Some(k) if k.shape == m.shape => {
                    self.err("X1011", m.pos, format!("`migrate {}` 的来源结构和 keep 现在的结构相同", m.keep))
                }
                Some(_) => {}
            }
            if !seen.insert((m.keep.as_str(), m.shape.as_str())) {
                self.err("X1011", m.pos, format!("`migrate {}` 有两个来源结构相同的", m.keep));
            }
            self.entry_ref(&m.func, m.pos);
        }
    }

    /// keep 的交接函数、migrate 的函数只能是 `entry`：它们不等待。
    fn entry_ref(&mut self, name: &str, pos: Pos) {
        if let Some(f) = self.func_ref(name, pos, Want::Call) {
            if f.kind != FuncKind::Entry {
                self.err("X1008", pos, format!("keep 的交接函数和 migrate 的函数要是 entry 函数，`@{name}` 不是"));
            }
        }
    }

    /// `键.成员`：键是接口依赖，成员存在。
    /// 测试用的宿主操作引用的 `target`（14.4）。
    fn test_target(&mut self, name: &str, pos: Pos) -> Option<&'a TestTarget> {
        let t = self.u.targets.iter().find(|t| t.name == name);
        if t.is_none() {
            self.err("X1003", pos, format!("单元里没有 `target {name}`"));
        }
        t
    }

    fn member(&mut self, r: &KeyRef, pos: Pos) -> Option<&'a IfaceMember> {
        let n = self.need(r, pos, false)?;
        let i = self.u.iface(&n.target)?;
        let m = i.member(&r.name);
        if m.is_none() {
            self.err("X1003", pos, format!("接口 `{}` 没有成员 `{}`", i.name, r.name));
        }
        m
    }

    /// `键.字段`：键是膜依赖，字段存在。
    fn field(&mut self, r: &KeyRef, pos: Pos) -> Option<&'a MembraneField> {
        let n = self.need(r, pos, true)?;
        let m = self.u.membrane(&n.target)?;
        let f = m.field(&r.name);
        if f.is_none() {
            self.err("X1003", pos, format!("膜 `{}` 没有字段 `{}`", m.name, r.name));
        }
        f
    }

    fn need(&mut self, r: &KeyRef, pos: Pos, membrane: bool) -> Option<&'a Need> {
        let u = self.u;
        let Some(n) = u.strand.iter().flat_map(|s| &s.needs).find(|n| n.key == r.key) else {
            self.err("X1003", pos, format!("线的头部没有依赖键 `{}`", r.key));
            return None;
        };
        if n.membrane != membrane {
            let msg = if membrane {
                format!("`{}` 是接口依赖，这里要膜依赖", r.key)
            } else {
                format!("`{}` 是膜依赖，这里要接口依赖", r.key)
            };
            self.err("X1004", pos, msg);
            return None;
        }
        Some(n)
    }
}

// ---------------------------------------------------------------- 函数

/// 值的定义处：块的序号和块内位置（块参数是 -1，第 i 条指令是 i，终结指令是指令条数）。
type At = (usize, i64);

/// 操作数要求的一类机器类型：判断函数和写进消息里的名字。
#[derive(Clone, Copy)]
struct Class(fn(MType) -> bool, &'static str);

const INT: Class = Class(MType::is_int, "整数");
const FLOAT: Class = Class(MType::is_float, "小数");
const NUM: Class = Class(|t| t.is_int() || t.is_float(), "整数或小数");
const INT_OR_PTR: Class = Class(|t| t.is_int() || t == MType::Ptr, "整数或 ptr");
const ANY: Class = Class(|_| true, "");

struct FnCheck<'v, 'a> {
    v: &'v mut Verifier<'a>,
    f: &'a Func,
    index: HashMap<&'a str, usize>,
    succs: Vec<Vec<usize>>,
    reachable: Vec<bool>,
    idom: Vec<usize>,
    defs: HashMap<Value, At>,
    types: HashMap<Value, MType>,
    /// 由 `func @名字` 得到的值，用来检查交给宿主的函数种类。
    func_of: HashMap<Value, &'a str>,
    /// 由 `slot`（或对它 `padd`）得到的值：不能交给 `step` 函数里的等待指令（13.4）。
    from_slot: HashSet<Value>,
}

impl<'v, 'a> FnCheck<'v, 'a> {
    fn new(v: &'v mut Verifier<'a>, f: &'a Func) -> Self {
        let n = f.blocks.len();
        FnCheck {
            v,
            f,
            index: HashMap::new(),
            succs: vec![Vec::new(); n],
            reachable: vec![false; n],
            idom: (0..n).collect(),
            defs: HashMap::new(),
            types: HashMap::new(),
            func_of: HashMap::new(),
            from_slot: HashSet::new(),
        }
    }

    fn err(&mut self, code: &'static str, pos: Pos, msg: impl Into<String>) {
        self.v.err(code, pos, msg);
    }

    fn run(mut self) {
        let f = self.f;
        if f.blocks.is_empty() {
            self.err("X1007", f.pos, format!("函数 `@{}` 没有块", f.name));
            return;
        }
        // 库单元没有线的头部，没有谁能引用 entry、step、step call 函数（xir.md 4.1、13.1）。
        if self.v.u.library && (f.kind == FuncKind::Entry || matches!(f.kind.step_use(), Some(StepUse::Scope | StepUse::Call))) {
            self.err("X1008", f.pos, format!("库单元里不能有 {} 函数", kind_text(f.kind)));
        }
        // 测试单元：`step call` 是测试本身（14.1），没有 entry、step 织入体。
        if self.v.u.test && (f.kind == FuncKind::Entry || matches!(f.kind.step_use(), Some(StepUse::Scope))) {
            self.err("X1008", f.pos, format!("测试单元里不能有 {} 函数", kind_text(f.kind)));
        }
        if let FuncKind::StepWith(sp) = f.kind {
            self.step_spec(sp);
        }
        if let Some((ps, rs)) = f.kind.signature() {
            if f.params != ps || f.rets != rs {
                let code = if matches!(f.kind, FuncKind::StepWith(_)) { "X1010" } else { "X1008" };
                self.err(
                    code,
                    f.pos,
                    format!("{} 函数的签名应为 ({}) -> ({})，这里是 ({}) -> ({})", f.kind.name(), sig(ps), sig(rs), sig(&f.params), sig(&f.rets)),
                );
            }
        }
        let entry = &f.blocks[0];
        if entry.params.len() != f.params.len() {
            self.err("X1005", entry.pos, format!("入口块的参数个数（{}）与函数的参数个数（{}）不同", entry.params.len(), f.params.len()));
        } else {
            for ((v, t), want) in entry.params.iter().zip(&f.params) {
                if t != want {
                    self.err("X1004", entry.pos, format!("入口块的参数 `{v}` 是 {t}，函数签名里是 {want}"));
                }
            }
        }
        for (i, b) in f.blocks.iter().enumerate() {
            if self.index.insert(b.name.as_str(), i).is_some() {
                self.err("X1002", b.pos, format!("块 `{}` 重复", b.name));
            }
        }
        for (i, b) in f.blocks.iter().enumerate() {
            for t in b.term.targets() {
                match self.index.get(t.block.as_str()) {
                    Some(0) => self.err("X1007", b.term_pos, format!("入口块 `{}` 不能作跳转目标", t.block)),
                    Some(&j) => self.succs[i].push(j),
                    None => self.err("X1003", b.term_pos, format!("没有块 `{}`", t.block)),
                }
            }
        }
        let order = self.dominators();
        // 值的定义处
        for (bi, b) in f.blocks.iter().enumerate() {
            for (v, t) in &b.params {
                self.define(*v, (bi, -1), b.pos);
                self.types.entry(*v).or_insert(*t);
            }
            for (ii, inst) in b.insts.iter().enumerate() {
                for r in &inst.results {
                    self.define(*r, (bi, ii as i64), inst.pos);
                }
            }
        }
        // 按逆后序检查可达的块（定义处总在使用处之前），再按书写顺序检查不可达的块。
        let mut seen = vec![false; f.blocks.len()];
        for bi in order.into_iter().chain(0..f.blocks.len()) {
            if !std::mem::replace(&mut seen[bi], true) {
                self.block(bi);
            }
        }
    }

    /// `step` 后面写的用途和帧（13.1、13.10）。
    fn step_spec(&mut self, sp: StepSpec) {
        let f = self.f;
        if self.v.u.version < Version::V0_2 {
            self.err("X1013", f.pos, format!("`{}` 要 xir 0.2：xir 0.1 的 step 函数后面不写用途和帧（13.10）", kind_text(f.kind)));
            return;
        }
        let what = format!("{} 函数 `@{}` ", kind_text(f.kind), f.name);
        match sp.frame {
            None if sp.purpose != StepUse::Scope => {
                self.err("X1010", f.pos, format!("{what}要写帧：`frame 大小 align 对齐`（13.1）"));
            }
            None => {}
            Some(fr) => {
                let min = sp.purpose.min_frame();
                self.v.frame(fr, f.pos, &format!("{what}的帧"), min);
                let align = sp.purpose.min_align();
                if valid_align(fr.align) && fr.align < align {
                    self.err("X1010", f.pos, format!("{what}的帧至少按 {align} 对齐，这里是 {}（13.1）", fr.align));
                }
            }
        }
    }

    fn define(&mut self, v: Value, at: At, pos: Pos) {
        if let std::collections::hash_map::Entry::Vacant(e) = self.defs.entry(v) {
            e.insert(at);
        } else {
            self.err("X1002", pos, format!("值 `{v}` 定义了两次"));
        }
    }

    /// 计算可达的块和直接支配者，返回可达块的逆后序。
    fn dominators(&mut self) -> Vec<usize> {
        let n = self.f.blocks.len();
        let mut post = Vec::new();
        let mut visited = vec![false; n];
        let mut stack = vec![(0usize, 0usize)];
        visited[0] = true;
        while let Some((b, k)) = stack.pop() {
            if let Some(&s) = self.succs[b].get(k) {
                stack.push((b, k + 1));
                if !visited[s] {
                    visited[s] = true;
                    stack.push((s, 0));
                }
            } else {
                post.push(b);
            }
        }
        let rpo: Vec<usize> = post.into_iter().rev().collect();
        let mut num = vec![usize::MAX; n];
        for (i, &b) in rpo.iter().enumerate() {
            num[b] = i;
            self.reachable[b] = true;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &rpo {
            for &s in &self.succs[b] {
                preds[s].push(b);
            }
        }
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in rpo.iter().skip(1) {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    new = if new == usize::MAX {
                        p
                    } else {
                        let (mut x, mut y) = (p, new);
                        while x != y {
                            while num[x] > num[y] {
                                x = idom[x];
                            }
                            while num[y] > num[x] {
                                y = idom[y];
                            }
                        }
                        x
                    };
                }
                if new != usize::MAX && idom[b] != new {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        for (b, d) in idom.into_iter().enumerate() {
            if d != usize::MAX {
                self.idom[b] = d;
            }
        }
        rpo
    }

    /// `a` 是否严格支配 `b`（两者都可达）。
    fn strictly_dominates(&self, a: usize, b: usize) -> bool {
        let mut x = b;
        while x != 0 {
            let up = self.idom[x];
            if up == a {
                return true;
            }
            if up == x {
                return false;
            }
            x = up;
        }
        false
    }

    /// 使用一个值：检查它有定义、在这里可用，返回它的类型（不知道时为 None，不再报错）。
    fn use_(&mut self, v: Value, at: At, pos: Pos) -> Option<MType> {
        let Some(&(db, dp)) = self.defs.get(&v) else {
            self.err("X1006", pos, format!("值 `{v}` 没有定义"));
            return None;
        };
        let (ub, up) = at;
        let ok = if !self.reachable[ub] {
            true
        } else if db == ub {
            dp < up
        } else {
            self.reachable[db] && self.strictly_dominates(db, ub)
        };
        if !ok {
            let why = if db == ub { "它在这里之后才定义" } else { "它的定义处不支配这里" };
            self.err("X1006", pos, format!("值 `{v}` 在这里不可用：{why}"));
            return None;
        }
        self.types.get(&v).copied()
    }

    /// 使用一个值，并要求它是 `want` 类型。
    fn expect(&mut self, v: Value, want: MType, at: At, pos: Pos, what: &str) {
        if let Some(t) = self.use_(v, at, pos) {
            if t != want {
                self.err("X1004", pos, format!("{what}要 {want}，`{v}` 是 {t}"));
            }
        }
    }

    /// 两个同类型的操作数，类型属于 `class`；返回这个类型。
    fn same(&mut self, a: Value, b: Value, at: At, pos: Pos, name: &str, class: Class) -> Option<MType> {
        let ta = self.one(a, at, pos, name, class);
        let tb = self.one(b, at, pos, name, class);
        match (ta, tb) {
            (Some(x), Some(y)) if x != y => {
                self.err("X1004", pos, format!("`{name}` 的两个操作数类型不同：`{a}` 是 {x}，`{b}` 是 {y}"));
                None
            }
            (Some(x), Some(_)) => Some(x),
            _ => None,
        }
    }

    fn one(&mut self, a: Value, at: At, pos: Pos, name: &str, class: Class) -> Option<MType> {
        let t = self.use_(a, at, pos)?;
        if (class.0)(t) {
            Some(t)
        } else {
            self.err("X1004", pos, format!("`{name}` 的操作数要是{}，`{a}` 是 {t}", class.1));
            None
        }
    }

    fn block(&mut self, bi: usize) {
        let f = self.f;
        let b = &f.blocks[bi];
        for (ii, inst) in b.insts.iter().enumerate() {
            let at = (bi, ii as i64);
            let rs = self.inst(inst, at);
            if rs.len() != inst.results.len() {
                self.err("X1005", inst.pos, format!("这条指令有 {} 个结果，这里写了 {} 个", rs.len(), inst.results.len()));
                continue;
            }
            for (r, t) in inst.results.iter().zip(rs) {
                if let Some(t) = t {
                    self.types.entry(*r).or_insert(t);
                }
            }
            match (&inst.op, inst.results.as_slice()) {
                (Op::Func(name), [r]) => {
                    self.func_of.insert(*r, name.as_str());
                }
                (Op::Slot { .. }, [r]) => {
                    self.from_slot.insert(*r);
                }
                (Op::Binary { op: BinaryOp::Padd, a, .. }, [r]) if self.from_slot.contains(a) => {
                    self.from_slot.insert(*r);
                }
                _ => {}
            }
        }
        self.term(bi);
    }

    /// 检查一条指令，返回它的结果类型（个数就是结果个数）。
    fn inst(&mut self, inst: &'a Inst, at: At) -> Vec<Option<MType>> {
        use MType::*;
        let pos = inst.pos;
        let u = self.v.u;
        match &inst.op {
            Op::Iconst { ty, value } => {
                if !ty.is_int() {
                    self.err("X1004", pos, format!("iconst 的类型要是整数类型，这里是 {ty}"));
                    return vec![None];
                }
                let bits = ty.bytes() * 8;
                let (min, max) = (-(1i128 << (bits - 1)), (1i128 << bits) - 1);
                if *value < min || *value > max {
                    self.err("X1012", pos, format!("{value} 装不进 {ty}"));
                }
                vec![Some(*ty)]
            }
            Op::Fconst { ty, value } => {
                if !ty.is_float() {
                    self.err("X1004", pos, format!("fconst 的类型要是小数类型，这里是 {ty}"));
                    return vec![None];
                }
                if *ty == F32 && value.is_finite() && !(*value as f32).is_finite() {
                    self.err("X1012", pos, format!("{value} 装不进 f32"));
                }
                vec![Some(*ty)]
            }
            Op::Null => vec![Some(Ptr)],
            Op::Data(n) => {
                if !u.data.iter().any(|d| &d.name == n) {
                    self.err("X1003", pos, format!("没有数据 `@{n}`"));
                }
                vec![Some(Ptr)]
            }
            Op::Func(n) => {
                match u.func(n) {
                    Some(g) if g.kind.step_use() == Some(StepUse::Local) => {
                        self.err("X1009", pos, format!("不能取 step local 函数 `@{n}` 的地址：它只能被直接 call（13.1）"));
                    }
                    Some(_) => {}
                    None if u.externs.iter().any(|e| &e.name == n) => {}
                    None => self.err("X1003", pos, format!("没有函数 `@{n}`")),
                }
                vec![Some(Ptr)]
            }
            Op::At { file, line } => {
                if u.version < Version::V0_2 {
                    self.err("X1013", pos, "`at` 要 xir 0.2（13.12）");
                } else if *file as usize >= u.sources.len() {
                    self.err("X1003", pos, format!("没有编号是 {file} 的源文件（`source {file} \"路径\"`）"));
                } else if *line == 0 {
                    self.err("X1012", pos, "行号从 1 开始");
                }
                vec![]
            }
            Op::Slot { align, .. } => {
                if !valid_align(*align) {
                    self.err("X1012", pos, format!("slot 的对齐 {align} 无效：应为 1 到 4096 之间的 2 的幂"));
                }
                vec![Some(Ptr)]
            }
            Op::Binary { op, a, b } => {
                use BinaryOp::*;
                let name = crate::names::name_of(crate::names::BINARY, op);
                match op {
                    Padd => {
                        self.expect(*a, Ptr, at, pos, "padd 的第一个操作数");
                        self.expect(*b, I64, at, pos, "padd 的第二个操作数");
                        vec![Some(Ptr)]
                    }
                    Pdiff => {
                        self.expect(*a, Ptr, at, pos, "pdiff 的操作数");
                        self.expect(*b, Ptr, at, pos, "pdiff 的操作数");
                        vec![Some(I64)]
                    }
                    Fadd | Fsub | Fmul | Fdiv => vec![self.same(*a, *b, at, pos, name, FLOAT)],
                    _ => vec![self.same(*a, *b, at, pos, name, INT)],
                }
            }
            Op::Unary { op, a } => {
                use UnaryOp::*;
                let name = crate::names::name_of(crate::names::UNARY, op);
                match op {
                    InegS | Bnot => vec![self.one(*a, at, pos, name, INT)],
                    Fneg | Fnearest | Ffloor | Fceil | Ftrunc => vec![self.one(*a, at, pos, name, FLOAT)],
                    Fpromote => {
                        self.expect(*a, F32, at, pos, "fpromote 的操作数");
                        vec![Some(F64)]
                    }
                    Fdemote => {
                        self.expect(*a, F64, at, pos, "fdemote 的操作数");
                        vec![Some(F32)]
                    }
                    Ptoi => {
                        self.expect(*a, Ptr, at, pos, "ptoi 的操作数");
                        vec![Some(I64)]
                    }
                    Itop => {
                        self.expect(*a, I64, at, pos, "itop 的操作数");
                        vec![Some(Ptr)]
                    }
                }
            }
            Op::Convert { op, to, a } => vec![self.convert(*op, *to, *a, at, pos)],
            Op::Icmp { cond, a, b } => {
                let name = crate::names::name_of(crate::names::ICMP, cond);
                let signed = matches!(cond, IntCC::Slt | IntCC::Sle | IntCC::Sgt | IntCC::Sge);
                self.same(*a, *b, at, pos, name, if signed { INT } else { INT_OR_PTR });
                vec![Some(I8)]
            }
            Op::Fcmp { cond, a, b } => {
                let name = crate::names::name_of(crate::names::FCMP, cond);
                self.same(*a, *b, at, pos, name, FLOAT);
                vec![Some(I8)]
            }
            Op::Select { cond, a, b } => {
                self.expect(*cond, I8, at, pos, "select 的条件");
                vec![self.same(*a, *b, at, pos, "select", ANY)]
            }
            Op::Load { ty, ptr, .. } => {
                self.expect(*ptr, Ptr, at, pos, "load 的地址");
                vec![Some(*ty)]
            }
            Op::Store { value, ptr, .. } => {
                self.use_(*value, at, pos);
                self.expect(*ptr, Ptr, at, pos, "store 的地址");
                vec![]
            }
            Op::Memcpy { dst, src, len } => {
                self.expect(*dst, Ptr, at, pos, "memcpy 的目标");
                self.expect(*src, Ptr, at, pos, "memcpy 的来源");
                self.expect(*len, I64, at, pos, "memcpy 的长度");
                vec![]
            }
            Op::Memset { dst, byte, len } => {
                self.expect(*dst, Ptr, at, pos, "memset 的目标");
                self.expect(*byte, I8, at, pos, "memset 的字节");
                self.expect(*len, I64, at, pos, "memset 的长度");
                vec![]
            }
            Op::Memcmp { a, b, len } => {
                self.expect(*a, Ptr, at, pos, "memcmp 的操作数");
                self.expect(*b, Ptr, at, pos, "memcmp 的操作数");
                self.expect(*len, I64, at, pos, "memcmp 的长度");
                vec![Some(I32)]
            }
            Op::Call { func, args } => {
                let (params, rets): (&[MType], &[MType]) = if let Some(g) = u.func(func) {
                    match g.kind.step_use() {
                        _ if g.kind == FuncKind::Local => {}
                        Some(StepUse::Local) if self.f.kind.is_step() => {}
                        Some(StepUse::Local) => {
                            self.err("X1009", pos, format!("只有 step 函数能 call step 函数，`@{func}` 是 step local 函数（13.1）"));
                        }
                        _ => {
                            let also = if u.version >= Version::V0_2 { "（step 函数里还可以调用 step local）" } else { "" };
                            self.err("X1009", pos, format!("`call` 只能调用 local 或 extern 函数{also}，`@{func}` 是 {} 函数", kind_text(g.kind)));
                        }
                    }
                    (&g.params, &g.rets)
                } else if let Some(e) = u.externs.iter().find(|e| &e.name == func) {
                    (&e.params, &e.rets)
                } else {
                    self.err("X1003", pos, format!("没有函数 `@{func}`"));
                    for a in args {
                        self.use_(*a, at, pos);
                    }
                    return vec![None; inst.results.len()];
                };
                self.args(args, params, at, pos, &format!("`@{func}`"));
                rets.iter().map(|t| Some(*t)).collect()
            }
            Op::CallPtr { params, rets, callee, args } => {
                self.expect(*callee, Ptr, at, pos, "call_ptr 的地址");
                if let Some(name) = self.func_of.get(callee).copied() {
                    if let Some(g) = u.func(name) {
                        if g.kind != FuncKind::Local {
                            self.err("X1009", pos, format!("call_ptr 只能调用 local 函数，`@{name}` 是 {} 函数", kind_text(g.kind)));
                        } else if &g.params != params || &g.rets != rets {
                            self.err("X1004", pos, format!("call_ptr 写的签名与 `@{name}` 的签名 ({}) -> ({}) 不同", sig(&g.params), sig(&g.rets)));
                        }
                    }
                }
                self.args(args, params, at, pos, "call_ptr");
                rets.iter().map(|t| Some(*t)).collect()
            }
            Op::Host(h) => {
                self.host(h, at, pos);
                h.results().iter().map(|t| Some(*t)).collect()
            }
        }
    }

    fn args(&mut self, args: &[Value], params: &[MType], at: At, pos: Pos, callee: &str) {
        if args.len() != params.len() {
            self.err("X1005", pos, format!("{callee} 要 {} 个参数，这里给了 {} 个", params.len(), args.len()));
            for a in args {
                self.use_(*a, at, pos);
            }
            return;
        }
        for (i, (a, p)) in args.iter().zip(params).enumerate() {
            self.expect(*a, *p, at, pos, &format!("{callee} 的第 {} 个参数", i + 1));
        }
    }

    fn convert(&mut self, op: ConvertOp, to: MType, a: Value, at: At, pos: Pos) -> Option<MType> {
        use ConvertOp::*;
        let name = crate::names::name_of(crate::names::CONVERT, &op);
        let (from_class, to_class) = match op {
            Sext | Uext | Itrunc => (INT, INT),
            Stof | Utof => (INT, FLOAT),
            Ftos | Ftou => (FLOAT, INT),
            Bitcast => (NUM, NUM),
        };
        let to_valid = (to_class.0)(to);
        if !to_valid {
            self.err("X1004", pos, format!("`{name}` 的目标要是{}类型，这里是 {to}", to_class.1));
        }
        let from = self.one(a, at, pos, name, from_class);
        if let (Some(t), true) = (from, to_valid) {
            let bad = match op {
                Sext | Uext => (to.bytes() <= t.bytes()).then(|| format!("`{name}.{to}` 要把更窄的整数扩展到 {to}，`{a}` 是 {t}")),
                Itrunc => (to.bytes() >= t.bytes()).then(|| format!("`itrunc.{to}` 要把更宽的整数截断到 {to}，`{a}` 是 {t}")),
                Bitcast => (to.bytes() != t.bytes() || to.is_int() == t.is_int())
                    .then(|| format!("`bitcast.{to}` 只能在同样大小的整数和小数之间转换，`{a}` 是 {t}")),
                _ => None,
            };
            if let Some(m) = bad {
                self.err("X1004", pos, m);
            }
        }
        to_valid.then_some(to)
    }

    fn host(&mut self, h: &'a Host, at: At, pos: Pos) {
        let name = h.name();
        for (i, (v, t)) in h.operands().into_iter().enumerate() {
            self.expect(v, t, at, pos, &format!("`{name}` 的第 {} 个参数", i + 1));
        }
        let u = self.v.u;
        match h {
            Host::Provide { key, .. } if !u.strand.iter().flat_map(|s| &s.gives).any(|g| &g.key == key) => {
                self.err("X1003", pos, format!("线的头部没有 `give {key}`"));
            }
            Host::Call { target, .. } | Host::Act { target, .. } => {
                let want = if matches!(h, Host::Call { .. }) { MemberKind::Fn } else { MemberKind::Act };
                if let Some(m) = self.v.member(target, pos) {
                    if m.kind != want {
                        let msg = if want == MemberKind::Fn {
                            format!("`{target}` 是 act 成员，要用 host.act")
                        } else {
                            format!("`{target}` 是 fn 成员，要用 host.call")
                        };
                        self.err("X1004", pos, msg);
                    } else if self.is_many(&target.key) {
                        self.err("X1004", pos, format!("`{}` 写了 many，要用 host.many_call（7.9）", target.key));
                    } else if want == MemberKind::Act && !u.strand.iter().flat_map(|s| &s.acts).any(|a| a.key == target.key && a.name == target.name) {
                        self.err("X1011", pos, format!("`{target}` 没有在线的头部用 `act {target}` 声明"));
                    }
                }
            }
            Host::Many { key } if !u.strand.iter().flat_map(|s| &s.needs).any(|n| &n.key == key) => {
                self.err("X1003", pos, format!("线的头部没有依赖键 `{key}`"));
            }
            Host::Many { key } if !self.is_many(key) => {
                self.err("X1004", pos, format!("`need {key}` 没有写 many，不能用 `{name}`（7.9）"));
            }
            Host::ManyCall { target, .. } => {
                if let Some(m) = self.v.member(target, pos) {
                    if m.kind != MemberKind::Fn {
                        self.err("X1004", pos, format!("`{target}` 是 act 成员，many 的依赖只能调用 fn（7.9）"));
                    } else if !self.is_many(&target.key) {
                        self.err("X1004", pos, format!("`need {}` 没有写 many，要用 host.call（7.9）", target.key));
                    }
                }
            }
            Host::FieldRead { target, .. } => {
                self.v.field(target, pos);
            }
            Host::Replace { keys, .. } => {
                for (i, k) in keys.iter().enumerate() {
                    if keys[..i].contains(k) {
                        self.err("X1004", pos, format!("`{name}` 的键 `{k}` 写了两次（7.7）"));
                        continue;
                    }
                    match u.strand.iter().flat_map(|s| &s.needs).find(|n| &n.key == k) {
                        None => self.err("X1003", pos, format!("线的头部没有依赖键 `{k}`")),
                        Some(n) if n.membrane => self.err("X1004", pos, format!("`{k}` 是膜，`{name}` 只能换提供接口的线（7.7）")),
                        Some(n) if !n.optional => self.err("X1004", pos, format!("`{k}` 是必需的依赖，`{name}` 的键要是 optional（7.7）")),
                        Some(_) => {}
                    }
                }
            }
            Host::FieldWait { target, .. } => {
                if let Some(f) = self.v.field(target, pos) {
                    if !u.is_scalar(&f.ty) {
                        self.err("X1004", pos, format!("`{name}` 只能等标量字段（整数、小数、Bool，以及底层是它们的 distinct），`{target}` 不是（7.4）"));
                    }
                }
            }
            Host::FieldWrite { target, .. } => {
                if let Some(f) = self.v.field(target, pos) {
                    if f.access == Access::Read {
                        self.err("X1004", pos, format!("膜字段 `{target}` 是只读的"));
                    } else if !u.strand.iter().flat_map(|s| &s.writes).any(|w| w.key == target.key && w.name == target.name) {
                        self.err("X1011", pos, format!("`{target}` 没有在线的头部用 `write {target}` 声明"));
                    }
                }
            }
            Host::State if u.library || u.test => {
                self.err("X1009", pos, "库单元、测试单元没有状态区，不能用 host.state");
            }
            _ if h.is_test_op() && !u.test => {
                self.err("X1014", pos, format!("`{name}` 只能写在测试单元里（14.2）"));
            }
            Host::TestWeave { target, .. } => {
                self.v.test_target(target, pos);
            }
            Host::TestTool { target, .. } | Host::TestDraft { target, .. } => {
                let draft = matches!(h, Host::TestDraft { .. });
                if let Some(t) = self.v.test_target(&target.key, pos) {
                    match t.tools.iter().find(|x| x.name == target.name) {
                        None => self.err("X1003", pos, format!("target `{}` 里没有声明工具 `{}`", t.name, target.name)),
                        Some(x) if x.ret.starts_with("Preview[") != draft => {
                            let why = if draft { "不返回草稿，用 `host.tool`" } else { "返回草稿，用 `host.draft`" };
                            self.err("X1003", pos, format!("工具 `{}` {why}（14.2）", target.name));
                        }
                        Some(_) => {}
                    }
                }
            }
            Host::TestServe { target, key, member, .. } => {
                if let Some(t) = self.v.test_target(target, pos) {
                    match t.gives.iter().find(|g| &g.key == key) {
                        None => self.err("X1003", pos, format!("target `{}` 里没有声明 `give {key}`", t.name)),
                        Some(g) => {
                            if let Some(i) = u.iface(&g.iface) {
                                if i.member(member).is_none() {
                                    self.err("X1003", pos, format!("接口 `{}` 没有成员 `{member}`", i.name));
                                }
                            }
                        }
                    }
                }
            }
            Host::ExpectFail { id, .. } => {
                if !u.expects.iter().any(|e| e.id == *id) {
                    self.err("X1003", pos, format!("单元里没有 `expect {id}`"));
                }
            }
            Host::Timer { .. } if !self.f.kind.is_step() => {
                self.err("X1009", pos, "host.timer 只能用在 step 函数里");
            }
            Host::Timer { .. } if u.version >= Version::V0_2 => {
                self.err("X1009", pos, "xir 0.2 的 step 函数里不能用 host.timer，等待一段时间用 `host.sleep nanos, cell`（13.4）");
            }
            Host::Undo { func, .. } | Host::AfterQuiet { func, .. } | Host::Pay { func, .. } => self.callback(*func, Want::Body, name, pos),
            Host::Together { func, .. } => self.callback(*func, Want::Branch, name, pos),
            _ => {}
        }
        self.wait_form(h, pos);
    }

    fn is_many(&self, key: &str) -> bool {
        self.v.u.strand.iter().flat_map(|s| &s.needs).any(|n| n.key == key && n.many)
    }

    /// 等待格和 `hold` 的写法（13.4、13.7、13.10）。
    fn wait_form(&mut self, h: &Host, pos: Pos) {
        let name = h.name();
        let step = self.f.kind.is_step();
        if self.v.u.version < Version::V0_2 {
            if matches!(h, Host::Many { .. } | Host::ManyNext | Host::ManyEnd | Host::ManyCall { .. }) {
                self.err("X1013", pos, format!("`{name}` 要 xir 0.2（7.9）"));
            } else if matches!(h, Host::Plug { .. } | Host::Inserted) {
                self.err("X1013", pos, format!("`{name}` 要 xir 0.2（7.8）"));
            } else if matches!(h, Host::Replace { .. }) {
                self.err("X1013", pos, format!("`{name}` 要 xir 0.2（7.7）"));
            } else if h.cell().is_some() {
                self.err("X1013", pos, format!("带等待格的 `{name}` 要 xir 0.2（13.4）"));
            } else if matches!(h, Host::Hold | Host::HoldEnd) {
                self.err("X1013", pos, format!("`{name}` 要 xir 0.2（13.7）"));
            } else if matches!(h, Host::OwnerEnter | Host::OwnerNext { .. } | Host::OwnerLeave { .. } | Host::OwnerKeep { .. } | Host::OwnerUndo | Host::Fresh) {
                self.err("X1013", pos, format!("`{name}` 要 xir 0.2（7.1）"));
            } else if matches!(h, Host::Now | Host::Mono) {
                self.err("X1013", pos, format!("`{name}` 要 xir 0.2（7.3）"));
            } else if matches!(h, Host::FieldWait { .. }) {
                self.err("X1013", pos, format!("`{name}` 要 xir 0.2（7.4）"));
            } else if matches!(h, Host::Reweave { .. } | Host::ReweaveError { .. }) {
                self.err("X1013", pos, format!("`{name}` 要 xir 0.2（7.6）"));
            }
            return;
        }
        if !h.can_wait() {
            return;
        }
        let extra = if matches!(h, Host::Together { .. }) { "snap, cell" } else { "cell" };
        match (step, h.cell().is_some()) {
            (true, false) => {
                self.err("X1009", pos, format!("xir 0.2 的 step 函数里要用带等待格的写法：最后多写 `{extra}`（13.4）"));
            }
            (false, true) if matches!(h, Host::Replace { .. } | Host::Plug { .. }) => {
                self.err("X1009", pos, format!("`{name}` 只能写在 step 函数里，不能写在 {} 函数里（7.7、7.8）", kind_text(self.f.kind)));
            }
            (false, true) => {
                self.err("X1009", pos, format!("只有 step 函数里能用带等待格的 `{name}`，{} 函数里不写 `{extra}`（13.4）", kind_text(self.f.kind)));
            }
            (true, true) => {
                for (v, t) in h.operands() {
                    if t == MType::Ptr && self.from_slot.contains(&v) {
                        self.err("X1009", pos, format!("`{name}` 的参数 `{v}` 来自 slot：step 函数返回 PENDING 时 slot 就失效了，要放在帧里或 host.owner_call 名下（13.4）"));
                    }
                }
            }
            (false, false) => {}
        }
    }

    /// 交给宿主回调的函数：能看出是哪个函数时，检查它的种类和用途（13.1）。
    fn callback(&mut self, v: Value, want: Want, op: &str, pos: Pos) {
        let Some(name) = self.func_of.get(&v).copied() else { return };
        let u = self.v.u;
        let kind = match u.func(name) {
            Some(g) if want.accepts(g.kind) => return,
            Some(g) => kind_text(g.kind),
            None if u.externs.iter().any(|e| e.name == name) => "外部".to_string(),
            None => return,
        };
        self.err("X1008", pos, format!("`{op}` 要的是 {} 函数，`@{name}` 是 {kind} 函数", want.text(u.version)));
    }

    fn term(&mut self, bi: usize) {
        let f = self.f;
        let b = &f.blocks[bi];
        let at = (bi, b.insts.len() as i64);
        let pos = b.term_pos;
        match &b.term {
            Term::Jump(t) => self.target(t, at, pos),
            Term::Brif { cond, then, other } => {
                self.expect(*cond, MType::I8, at, pos, "brif 的条件");
                self.target(then, at, pos);
                self.target(other, at, pos);
            }
            Term::Switch { value, default, cases } => {
                let ty = self.one(*value, at, pos, "switch", INT);
                // 按值的位宽截取后再判重：i8 的 -1 和 255 是同一个值（xir.md 8.5）。
                let mut seen = HashSet::new();
                for (n, _) in cases {
                    let key = match ty {
                        Some(t) => n.rem_euclid(1i128 << (t.bytes() * 8)),
                        None => *n,
                    };
                    if !seen.insert(key) {
                        self.err("X1002", pos, format!("switch 的分支值 {n} 重复"));
                    }
                    if let Some(t) = ty {
                        let bits = t.bytes() * 8;
                        if *n < -(1i128 << (bits - 1)) || *n > (1i128 << bits) - 1 {
                            self.err("X1012", pos, format!("switch 的分支值 {n} 装不进 {t}"));
                        }
                    }
                }
                self.target(default, at, pos);
                for (_, t) in cases {
                    self.target(t, at, pos);
                }
            }
            Term::Return(vs) => {
                if vs.len() != f.rets.len() {
                    self.err("X1005", pos, format!("函数返回 {} 个值，这里 return 了 {} 个", f.rets.len(), vs.len()));
                    for v in vs {
                        self.use_(*v, at, pos);
                    }
                } else {
                    for (i, (v, t)) in vs.iter().zip(&f.rets).enumerate() {
                        self.expect(*v, *t, at, pos, &format!("第 {} 个返回值", i + 1));
                    }
                }
            }
            Term::Fail { text, len } => {
                self.expect(*text, MType::Ptr, at, pos, "fail 的原因文字");
                self.expect(*len, MType::I64, at, pos, "fail 的原因长度");
            }
            Term::Cancel => {}
        }
    }

    fn target(&mut self, t: &Target, at: At, pos: Pos) {
        let Some(&j) = self.index.get(t.block.as_str()) else {
            for a in &t.args {
                self.use_(*a, at, pos);
            }
            return;
        };
        let params = &self.f.blocks[j].params;
        if params.len() != t.args.len() {
            self.err("X1005", pos, format!("块 `{}` 有 {} 个参数，这里给了 {} 个", t.block, params.len(), t.args.len()));
            for a in &t.args {
                self.use_(*a, at, pos);
            }
            return;
        }
        for (a, (_, ty)) in t.args.iter().zip(params) {
            self.expect(*a, *ty, at, pos, &format!("跳到 `{}` 的参数", t.block));
        }
    }
}
