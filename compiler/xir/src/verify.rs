//! 校验（第 10 节）：名字、引用、类型、个数、支配关系、布局、线的头部。

use std::collections::{HashMap, HashSet};

use x_syntax::{many, Diag};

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
            Want::Call if new => "entry or step call",
            Want::Call => "entry",
            Want::Branch if new => "branch or step branch",
            Want::Branch => "branch",
            Want::Body if new => "thunk or step body",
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
                self.err("X1002", t.pos, format!("duplicate type `{}`", t.name));
            }
        }
        let mut ifaces = HashSet::new();
        for i in &u.ifaces {
            if !ifaces.insert(i.name.as_str()) {
                self.err("X1002", i.pos, format!("duplicate interface `{}`", i.name));
            }
        }
        let mut membranes = HashSet::new();
        for m in &u.membranes {
            if !membranes.insert(m.name.as_str()) {
                self.err("X1002", m.pos, format!("duplicate membrane `{}`", m.name));
            }
        }
        // 函数和数据共用一个名字空间（镜像里的符号）。
        let mut syms = HashSet::new();
        let all = u.data.iter().map(|d| (&d.name, d.pos)).chain(u.externs.iter().map(|e| (&e.name, e.pos))).chain(u.funcs.iter().map(|f| (&f.name, f.pos)));
        for (name, pos) in all {
            if !syms.insert(name.as_str()) {
                self.err("X1002", pos, format!("duplicate `@{name}`: functions and data share one set of names"));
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
                self.err("X1011", pos, "only a test unit (`unit ... test`) can have target, test and expect (14.1)");
            }
            return;
        }
        if u.version < Version::V0_2 {
            self.err("X1013", Pos { line: 2, col: 1 }, "a test unit needs xir 0.2 (section 14)");
        }
        let mut names = HashSet::new();
        for t in &u.targets {
            if !names.insert(t.name.as_str()) {
                self.err("X1011", t.pos, format!("duplicate target `{}`", t.name));
            }
            let mut tools = HashSet::new();
            for tool in &t.tools {
                if !tools.insert(tool.name.as_str()) {
                    self.err("X1011", tool.pos, format!("target `{}` has a duplicate tool `{}`", t.name, tool.name));
                }
                for (_, ty) in &tool.params {
                    self.type_text(ty, tool.pos);
                }
                self.type_text(&tool.ret, tool.pos);
            }
            let mut keys = HashSet::new();
            for g in &t.gives {
                if !keys.insert(g.key.as_str()) {
                    self.err("X1011", g.pos, format!("target `{}` has a duplicate give key `{}`", t.name, g.key));
                }
                match u.iface(&g.iface) {
                    None => self.err("X1003", g.pos, format!("interface `{}` is not declared in the unit", g.iface)),
                    Some(i) if i.major != g.major => {
                        self.err("X1011", g.pos, format!("`give {}` says @{}, but the unit declares @{}", g.key, g.major, i.major))
                    }
                    Some(_) => {}
                }
            }
        }
        for t in &u.tests {
            if let Some(f) = self.func_ref(&t.func, t.pos, Want::Call) {
                if f.kind == FuncKind::Entry {
                    self.err("X1008", t.pos, format!("the function of test `{}` must be a step call function, but `@{}` is an entry function", t.desc, t.func));
                }
            }
        }
        for (i, e) in u.expects.iter().enumerate() {
            if e.id != i as u64 {
                self.err("X1011", e.pos, format!("expect is numbered from 0 without gaps: expected {i} here, found {}", e.id));
            }
            let mut seen = HashSet::new();
            for s in &e.shows {
                if !seen.insert(s.source.as_str()) {
                    self.err("X1011", s.pos, format!("expect {} shows `{}` twice", e.id, s.source));
                }
                self.type_text(&s.ty, s.pos);
                let Ok(t) = xtype::parse(&s.ty) else { continue };
                if let Ok(l) = self.layouts.of(&t) {
                    if l.align > 0 && !s.offset.is_multiple_of(l.align) {
                        self.err("X1010", s.pos, format!("`{}` is `{}`, and its offset {} is not a multiple of its alignment {}", s.source, s.ty, s.offset, l.align));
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
                self.err("X1001", pos, format!("type `{text}` is written wrong: {m}"));
                return None;
            }
        };
        let c = match xtype::canonical(&t) {
            Ok(c) => c,
            Err(m) => {
                self.err("X1001", pos, format!("type `{text}` is written wrong: {m}"));
                return None;
            }
        };
        let canon = c.to_string();
        if canon != text {
            self.err_hint("X1001", pos, format!("type `{text}` is not in the canonical form"), format!("write `{canon}` (3.4)"));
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
                self.err_hint("X1010", pos, format!("the type table has no `{n}`"), "every type of your own in a signature needs its layout in the type table (3.5)");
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
                    self.err("X1001", t.pos, "a name in the type table cannot be a union");
                    continue;
                }
                XType::Named { name, .. } => {
                    if xtype::is_builtin(name) {
                        self.err("X1010", t.pos, format!("`{name}` is a built-in type, so it cannot be in the type table"));
                        continue;
                    }
                    if !name.contains('.') {
                        self.err_hint("X1001", t.pos, format!("`{name}` is not a full name"), "write a type of your own as the full module name, `.` and the type name (3.4)");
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
                        self.err("X1002", t.pos, format!("`{}` has a duplicate field `{d}`", t.name));
                    }
                    for f in fields {
                        self.type_text(&f.ty, t.pos);
                    }
                }
                TypeKind::Choice { variants, .. } => {
                    let mut seen = HashSet::new();
                    for v in variants {
                        if !seen.insert(v.name.as_str()) {
                            self.err("X1002", t.pos, format!("`{}` has a duplicate case `{}`", t.name, v.name));
                        }
                        for d in dup_fields(&v.fields) {
                            self.err("X1002", t.pos, format!("case `{1}` of `{0}` has a duplicate field `{d}`", t.name, v.name));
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
                    format!("`{}` says size {size} align {align}, but by section 3 it is size {} align {}", t.name, layout.size, layout.align),
                );
            }
            for ((vname, fields), want) in groups.iter().zip(offs.iter()) {
                for (f, w) in fields.iter().zip(want.iter()) {
                    if f.offset != *w {
                        let place = if vname.is_empty() { format!("field `{}`", f.name) } else { format!("field `{}` of case `{vname}`", f.name) };
                        self.err("X1010", t.pos, format!("{place} of `{}` is at @{}, but by section 3 it must be at @{w}", t.name, f.offset));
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
                self.err("X1002", pos, format!("{owner} has a duplicate parameter `{n}`"));
            }
            self.type_text(t, pos);
        }
    }

    fn iface(&mut self, i: &'a Iface) {
        let mut seen = HashSet::new();
        for m in &i.members {
            if !seen.insert(m.name.as_str()) {
                self.err("X1002", m.pos, format!("interface `{}` has a duplicate member `{}`", i.name, m.name));
            }
            self.params(&m.params, m.pos, &format!("member `{}`", m.name));
            self.type_text(&m.ret, m.pos);
        }
        if i.remote {
            if self.u.version == Version::V0_1 {
                self.err("X1013", i.pos, "`remote` needs xir 0.2 (5.1)");
            }
            if let Err((pos, m)) = crate::wire::check(i, &self.u.types) {
                self.err_hint("X1015", pos, m, "remote.md sections 2 and 7");
            }
        }
    }

    fn membrane(&mut self, m: &'a Membrane) {
        if m.source.is_empty() {
            self.err("X1001", m.pos, format!("membrane `{}` needs `from shared \"name\"`", m.name));
        }
        let mut seen = HashSet::new();
        let mut spans: Vec<(u64, u64, &str)> = Vec::new();
        for f in &m.fields {
            if !seen.insert(f.name.as_str()) {
                self.err("X1002", f.pos, format!("membrane `{}` has a duplicate field `{}`", m.name, f.name));
            }
            self.type_text(&f.ty, f.pos);
            // 共享内存里的字段（5.3）：平铺的类型、按对齐放、互不重叠。
            let Ok(t) = xtype::parse(&f.ty) else { continue };
            if let Err(why) = self.shm(&t, 0) {
                self.err_hint("X1010", f.pos, format!("membrane field `{}` cannot be in shared memory: {why}", f.name), "it can only be Bool, an integer, F32, F64, a distinct of these, or a record whose fields are all of these types (5.3)");
                continue;
            }
            let Ok(l) = self.layouts.of(&t) else { continue };
            if f.offset % l.align != 0 {
                self.err("X1010", f.pos, format!("the offset of membrane field `{}`, {:#x}, is not a multiple of its alignment {}", f.name, f.offset, l.align));
                continue;
            }
            let end = f.offset.saturating_add(l.size);
            if let Some(&(_, _, other)) = spans.iter().find(|(a, b, _)| f.offset < *b && *a < end && l.size > 0) {
                self.err("X1010", f.pos, format!("membrane field `{}` overlaps `{other}`", f.name));
                continue;
            }
            spans.push((f.offset, end, f.name.as_str()));
        }
    }

    /// 能不能放进共享内存：没有指针、没有标签，别的语言能按字节读写。
    fn shm(&self, t: &XType, depth: u32) -> Result<(), String> {
        let XType::Named { name, .. } = t else { return Err(format!("`{t}` is not a type that shared memory supports")) };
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
                        self.shm(&ft, depth + 1).map_err(|why| format!("field `{}` of `{text}`: {why}", fl.name))?;
                    }
                }
                Ok(())
            }
            Some(TypeKind::Choice { .. }) => Err(format!("`{text}` is a tagged value")),
            None if xtype::is_builtin(name) => Err(format!("`{text}` is not a type that shared memory supports")),
            None => Ok(()),
        }
    }

    // ------------------------------------------------------------ 线的头部

    /// `net`、`key`、`listen` 行（6.4，v0.2；net.md 第 3、4 节）。
    fn net_lines(&mut self, u: &Unit, s: &Strand) {
        let old = u.version < Version::V0_2;
        for n in &s.nets {
            if old {
                self.err("X1013", n.pos, "`net` needs xir 0.2 (6.4)");
            } else if let Err(why) = check_net_pattern(&n.pattern) {
                self.err("X1011", n.pos, format!("network scope `{}` is written wrong: {why}", n.pattern));
            }
        }
        let client = s.needs.iter().any(|n| !n.membrane && is_net_client(&n.target) && n.major == 1);
        let mut keys = HashSet::new();
        for k in &s.keys {
            if old {
                self.err("X1013", k.pos, "`key` needs xir 0.2 (6.4)");
                continue;
            }
            if let Err(why) = check_key_name(&k.name) {
                self.err("X1011", k.pos, format!("key name `{}` is written wrong: {why}", k.name.escape_debug()));
            }
            if !keys.insert(k.name.as_str()) {
                self.err("X1011", k.pos, format!("key `{}` is given twice", k.name.escape_debug()));
            }
            if !client {
                self.err("X1011", k.pos, format!("`key` only works for a strand that needs `{NET_HTTP}`, `{NET_LIVE}` or `{NET_SOCKET}` @1"));
            }
        }
        let mut addrs = HashSet::new();
        for l in &s.listens {
            if old {
                self.err("X1013", l.pos, "`listen` needs xir 0.2 (6.4)");
                continue;
            }
            if let Err(why) = check_listen_addr(&l.addr) {
                self.err("X1011", l.pos, format!("listen address `{}` is written wrong: {why}", l.addr));
            }
            if !addrs.insert(l.addr.as_str()) {
                self.err("X1011", l.pos, format!("listen address `{}` is given twice", l.addr));
            }
            match s.gives.iter().find(|g| g.key == l.key) {
                None => self.err("X1011", l.pos, format!("`{}` in `listen` is not a give key of this strand", l.key)),
                Some(g) if g.iface != NET_HANDLER || g.major != 1 => self.err(
                    "X1011",
                    l.pos,
                    format!("`listen` must lead to `{NET_HANDLER}` @1, but `{}` gives `{}` @{}", l.key, g.iface, g.major),
                ),
                Some(_) => {}
            }
        }
    }

    fn frame(&mut self, f: Frame, pos: Pos, what: &str, min: u64) {
        if !valid_align(f.align) {
            self.err("X1010", pos, format!("the alignment of {what}, {}, is invalid: it must be a power of 2 from 1 to 4096", f.align));
        } else if !f.size.is_multiple_of(f.align) {
            self.err("X1010", pos, format!("the size of {what}, {}, is not a multiple of its alignment {}", f.size, f.align));
        }
        if f.size < min {
            self.err("X1010", pos, format!("{what} needs at least {min} bytes: offset 0 holds the i32 number of the resume point (8.3)"));
        }
    }

    /// 线的头部引用的函数：要存在，种类和用途要对（13.1）。
    fn func_ref(&mut self, name: &str, pos: Pos, want: Want) -> Option<&'a Func> {
        let u = self.u;
        let want_text = want.text(u.version);
        match u.func(name) {
            Some(f) if !want.accepts(f.kind) => {
                self.err("X1008", pos, format!("`@{name}` must be a function of kind {want_text}, but it is {}", kind_text(f.kind)));
                None
            }
            Some(f) => Some(f),
            None if u.externs.iter().any(|e| e.name == name) => {
                self.err("X1008", pos, format!("`@{name}` is an external function, but a function of kind {want_text} is needed"));
                None
            }
            None => {
                self.err("X1003", pos, format!("there is no function `@{name}`"));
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
                    format!("{what} has frame {} align {}, but `@{name}` has frame {} align {}", frame.size, frame.align, fr.size, fr.align),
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
                self.err("X1011", Pos { line: 1, col: 1 }, "the unit needs a strand header, `strand`");
                return;
            }
            (Some(s), true) => {
                let what = if u.test { "a test unit (`unit ... test`)" } else { "a library unit (`unit ... library`)" };
                self.err("X1011", s.pos, format!("{what} cannot have a strand header"));
                return;
            }
        };
        if s.name != u.name {
            self.err("X1011", s.pos, format!("the strand name `{}` differs from the unit name `{}`", s.name, u.name));
        }
        self.frame(s.state, s.pos, "the state area", 0);
        if s.stateless {
            if u.version < Version::V0_2 {
                self.err("X1013", s.pos, "`stateless` needs xir 0.2 (13.8)");
            } else if s.state.size != 0 {
                self.err("X1011", s.pos, format!("with `stateless` the size of the state area must be 0, but it is {} (13.8)", s.state.size));
            }
        }
        let mut keys: HashSet<&str> = HashSet::new();
        for n in &s.needs {
            if !keys.insert(n.key.as_str()) {
                self.err("X1011", n.pos, format!("duplicate dependency key `{}`", n.key));
            }
            let major = if n.membrane {
                u.membrane(&n.target).map(|m| m.major).ok_or("membrane")
            } else {
                u.iface(&n.target).map(|i| i.major).ok_or("interface")
            };
            match major {
                Err(what) => self.err("X1003", n.pos, format!("{what} `{}` is not declared in the unit", n.target)),
                Ok(_) if n.many && u.version < Version::V0_2 => self.err("X1013", n.pos, "`many` needs xir 0.2 (7.9)"),
                Ok(_) if n.many && (n.optional || n.membrane) => {
                    self.err("X1011", n.pos, format!("`need {}` is many, so it cannot be a membrane or optional (7.9)", n.key));
                }
                Ok(m) if m != n.major => {
                    self.err("X1011", n.pos, format!("`need {}` asks for @{}, but the unit declares @{m}", n.key, n.major))
                }
                Ok(_) => {}
            }
        }
        for g in &s.gives {
            if !keys.insert(g.key.as_str()) {
                self.err("X1011", g.pos, format!("duplicate dependency key `{}`", g.key));
            }
            match u.iface(&g.iface) {
                None => self.err("X1003", g.pos, format!("interface `{}` is not declared in the unit", g.iface)),
                Some(_) if g.many && u.version < Version::V0_2 => self.err("X1013", g.pos, "`many` needs xir 0.2 (7.9)"),
                Some(i) if i.major != g.major => {
                    self.err("X1011", g.pos, format!("`give {}` says @{}, but the unit declares @{}", g.key, g.major, i.major))
                }
                Some(_) => {}
            }
        }
        self.net_lines(u, s);
        match &s.weave {
            None => self.err("X1011", s.pos, "the strand header needs `weave`"),
            Some(w) => {
                self.scope_ref(&w.func, w.pos, w.frame, "the weave block");
                self.frame(w.frame, w.pos, "the frame of the weave block", 4);
            }
        }
        let mut paths = HashSet::new();
        for d in &s.durings {
            let mut seen = HashSet::new();
            for k in &d.path {
                if !seen.insert(k.as_str()) {
                    self.err("X1011", d.pos, format!("`{k}` appears twice in the path of `during`"));
                }
                if !s.needs.iter().any(|n| &n.key == k) {
                    self.err("X1011", d.pos, format!("`{k}` in the path of `during` is not a key of a need"));
                }
                if s.needs.iter().any(|n| &n.key == k && n.many) {
                    self.err("X1011", d.pos, format!("`{k}` in the path of `during` is many, so it does not come and go as one (7.9)"));
                }
            }
            if !paths.insert(d.path.clone()) {
                self.err("X1011", d.pos, format!("duplicate `during {}`", d.path.join(" ")));
            }
            self.scope_ref(&d.func, d.pos, d.frame, "the during block");
            self.frame(d.frame, d.pos, "the frame of the during block", 4);
        }
        let mut tools = HashSet::new();
        for t in &s.tools {
            if !tools.insert(t.name.as_str()) {
                self.err("X1002", t.pos, format!("duplicate tool `{}`", t.name));
            }
            self.params(&t.params, t.pos, &format!("tool `{}`", t.name));
            self.type_text(&t.ret, t.pos);
            let preview = matches!(xtype::parse(&t.ret), Ok(XType::Named { ref name, .. }) if name == "Preview");
            match &t.imp {
                ToolImpl::Entry(f) => {
                    if preview {
                        self.err("X1011", t.pos, format!("tool `{}` returns Preview[T], so it needs `draft @function apply @function`", t.name));
                    }
                    self.func_ref(f, t.pos, Want::Call);
                }
                ToolImpl::Preview { draft, apply } => {
                    if !preview {
                        self.err("X1011", t.pos, format!("tool `{}` has draft and apply, so its return type must be Preview[T]", t.name));
                    }
                    self.func_ref(draft, t.pos, Want::Call);
                    self.func_ref(apply, t.pos, Want::Call);
                }
            }
        }
        let mut acts = HashSet::new();
        for a in &s.acts {
            if !acts.insert((a.key.as_str(), a.name.as_str())) {
                self.err("X1011", a.pos, format!("duplicate `act {a}`"));
            }
            if let Some(m) = self.member(a, a.pos) {
                if m.kind != MemberKind::Act {
                    self.err("X1011", a.pos, format!("`{a}` is a fn member, but `act` in the strand header only lists act members"));
                }
            }
        }
        let mut writes = HashSet::new();
        for w in &s.writes {
            if !writes.insert((w.key.as_str(), w.name.as_str())) {
                self.err("X1011", w.pos, format!("duplicate `write {w}`"));
            }
            if let Some(f) = self.field(w, w.pos) {
                if f.access == Access::Read {
                    self.err("X1011", w.pos, format!("membrane field `{w}` is read-only"));
                }
            }
        }
        self.keeps(s);
        self.fields(s);
    }

    /// 字段表（6.3a）。
    fn fields(&mut self, s: &'a Strand) {
        if !s.fields.is_empty() && self.u.version < Version::V0_2 {
            self.err("X1013", s.pos, "`field` needs xir 0.2 (6.3a)");
            return;
        }
        let mut names = HashSet::new();
        for f in &s.fields {
            if !names.insert(f.name.as_str()) {
                self.err("X1011", f.pos, format!("duplicate field `{}`", f.name));
            }
            self.type_text(&f.ty, f.pos);
            let Some(Ok(l)) = self.type_syntax(&f.ty, f.pos).map(|t| self.layouts.of(&t)) else { continue };
            if f.at % l.align != 0 || f.at + l.size > s.state.size {
                self.err("X1010", f.pos, format!("field `{}` at {}, size {} and alignment {}, is outside the state area or not aligned", f.name, f.at, l.size, l.align));
            }
        }
    }

    /// keep 表和 migrate 表（6.3）。
    fn keeps(&mut self, s: &'a Strand) {
        let u = self.u;
        if (!s.keeps.is_empty() || !s.migrates.is_empty()) && u.version < Version::V0_2 {
            self.err("X1013", s.pos, "`keep` and `migrate` need xir 0.2 (6.3)");
            return;
        }
        let mut names = HashSet::new();
        let mut flags = HashSet::new();
        for k in &s.keeps {
            if !names.insert(k.name.as_str()) {
                self.err("X1011", k.pos, format!("duplicate keep `{}`", k.name));
            }
            self.type_text(&k.ty, k.pos);
            if let Some(t) = self.type_syntax(&k.ty, k.pos) {
                if let Ok(l) = self.layouts.of(&t) {
                    if k.at % l.align != 0 || k.at + l.size > s.state.size {
                        self.err("X1010", k.pos, format!("keep `{}` at {}, size {} and alignment {}, is outside the state area or not aligned", k.name, k.at, l.size, l.align));
                    } else if k.flag >= k.at && k.flag < k.at + l.size {
                        self.err("X1010", k.pos, format!("the flag of keep `{}` overlaps its value", k.name));
                    }
                }
            }
            if k.flag >= s.state.size {
                self.err("X1010", k.pos, format!("the flag of keep `{}` at {} is outside the state area", k.name, k.flag));
            }
            if !flags.insert(k.flag) {
                self.err("X1010", k.pos, format!("the flag of keep `{}` overlaps the flag of another keep", k.name));
            }
            if k.shape.is_empty() {
                self.err("X1011", k.pos, format!("the structure text of keep `{}` is empty", k.name));
            }
            self.entry_ref(&k.out, k.pos);
            self.entry_ref(&k.inp, k.pos);
        }
        let mut seen = HashSet::new();
        for m in &s.migrates {
            match s.keeps.iter().find(|k| k.name == m.keep) {
                None => self.err("X1011", m.pos, format!("`migrate {}` has no matching keep", m.keep)),
                Some(k) if k.shape == m.shape => {
                    self.err("X1011", m.pos, format!("the source structure of `migrate {}` is the same as the current structure of the keep", m.keep))
                }
                Some(_) => {}
            }
            if !seen.insert((m.keep.as_str(), m.shape.as_str())) {
                self.err("X1011", m.pos, format!("`migrate {}` has two sources with the same structure", m.keep));
            }
            self.entry_ref(&m.func, m.pos);
        }
    }

    /// keep 的交接函数、migrate 的函数只能是 `entry`：它们不等待。
    fn entry_ref(&mut self, name: &str, pos: Pos) {
        if let Some(f) = self.func_ref(name, pos, Want::Call) {
            if f.kind != FuncKind::Entry {
                self.err("X1008", pos, format!("the hand-over function of a keep and the function of a migrate must be entry functions, and `@{name}` is not"));
            }
        }
    }

    /// `键.成员`：键是接口依赖，成员存在。
    /// 测试用的宿主操作引用的 `target`（14.4）。
    fn test_target(&mut self, name: &str, pos: Pos) -> Option<&'a TestTarget> {
        let t = self.u.targets.iter().find(|t| t.name == name);
        if t.is_none() {
            self.err("X1003", pos, format!("the unit has no `target {name}`"));
        }
        t
    }

    fn member(&mut self, r: &KeyRef, pos: Pos) -> Option<&'a IfaceMember> {
        let n = self.need(r, pos, false)?;
        let i = self.u.iface(&n.target)?;
        let m = i.member(&r.name);
        if m.is_none() {
            self.err("X1003", pos, format!("interface `{}` has no member `{}`", i.name, r.name));
        }
        m
    }

    /// `键.字段`：键是膜依赖，字段存在。
    fn field(&mut self, r: &KeyRef, pos: Pos) -> Option<&'a MembraneField> {
        let n = self.need(r, pos, true)?;
        let m = self.u.membrane(&n.target)?;
        let f = m.field(&r.name);
        if f.is_none() {
            self.err("X1003", pos, format!("membrane `{}` has no field `{}`", m.name, r.name));
        }
        f
    }

    fn need(&mut self, r: &KeyRef, pos: Pos, membrane: bool) -> Option<&'a Need> {
        let u = self.u;
        let Some(n) = u.strand.iter().flat_map(|s| &s.needs).find(|n| n.key == r.key) else {
            self.err("X1003", pos, format!("the strand header has no dependency key `{}`", r.key));
            return None;
        };
        if n.membrane != membrane {
            let msg = if membrane {
                format!("`{}` is an interface dependency, but a membrane dependency is needed", r.key)
            } else {
                format!("`{}` is a membrane dependency, but an interface dependency is needed", r.key)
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

const INT: Class = Class(MType::is_int, "an integer");
const FLOAT: Class = Class(MType::is_float, "a float");
const NUM: Class = Class(|t| t.is_int() || t.is_float(), "an integer or a float");
const INT_OR_PTR: Class = Class(|t| t.is_int() || t == MType::Ptr, "an integer or a ptr");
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
            self.err("X1007", f.pos, format!("function `@{}` has no blocks", f.name));
            return;
        }
        // 库单元没有线的头部，没有谁能引用 entry、step、step call 函数（xir.md 4.1、13.1）。
        if self.v.u.library && (f.kind == FuncKind::Entry || matches!(f.kind.step_use(), Some(StepUse::Scope | StepUse::Call))) {
            self.err("X1008", f.pos, format!("a library unit cannot have a function of kind {}", kind_text(f.kind)));
        }
        // 测试单元：`step call` 是测试本身（14.1），没有 entry、step 织入体。
        if self.v.u.test && (f.kind == FuncKind::Entry || matches!(f.kind.step_use(), Some(StepUse::Scope))) {
            self.err("X1008", f.pos, format!("a test unit cannot have a function of kind {}", kind_text(f.kind)));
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
                    format!("the signature of a function of kind {} must be ({}) -> ({}), but it is ({}) -> ({})", f.kind.name(), sig(ps), sig(rs), sig(&f.params), sig(&f.rets)),
                );
            }
        }
        let entry = &f.blocks[0];
        if entry.params.len() != f.params.len() {
            self.err("X1005", entry.pos, format!("the entry block has {} parameters, but the function has {}", entry.params.len(), f.params.len()));
        } else {
            for ((v, t), want) in entry.params.iter().zip(&f.params) {
                if t != want {
                    self.err("X1004", entry.pos, format!("parameter `{v}` of the entry block is {t}, but the function signature says {want}"));
                }
            }
        }
        for (i, b) in f.blocks.iter().enumerate() {
            if self.index.insert(b.name.as_str(), i).is_some() {
                self.err("X1002", b.pos, format!("duplicate block `{}`", b.name));
            }
        }
        for (i, b) in f.blocks.iter().enumerate() {
            for t in b.term.targets() {
                match self.index.get(t.block.as_str()) {
                    Some(0) => self.err("X1007", b.term_pos, format!("the entry block `{}` cannot be a jump target", t.block)),
                    Some(&j) => self.succs[i].push(j),
                    None => self.err("X1003", b.term_pos, format!("there is no block `{}`", t.block)),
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
            self.err("X1013", f.pos, format!("`{}` needs xir 0.2: a step function of xir 0.1 has no purpose or frame (13.10)", kind_text(f.kind)));
            return;
        }
        let what = format!("{} function `@{}`", kind_text(f.kind), f.name);
        match sp.frame {
            None if sp.purpose != StepUse::Scope => {
                self.err("X1010", f.pos, format!("{what} needs a frame: `frame size align alignment` (13.1)"));
            }
            None => {}
            Some(fr) => {
                let min = sp.purpose.min_frame();
                self.v.frame(fr, f.pos, &format!("the frame of {what}"), min);
                let align = sp.purpose.min_align();
                if valid_align(fr.align) && fr.align < align {
                    self.err("X1010", f.pos, format!("the frame of {what} must be aligned to at least {align}, but it is {} (13.1)", fr.align));
                }
            }
        }
    }

    fn define(&mut self, v: Value, at: At, pos: Pos) {
        if let std::collections::hash_map::Entry::Vacant(e) = self.defs.entry(v) {
            e.insert(at);
        } else {
            self.err("X1002", pos, format!("value `{v}` is defined twice"));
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
            self.err("X1006", pos, format!("value `{v}` is not defined"));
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
            let why = if db == ub { "it is only defined after this point" } else { "its definition does not dominate this point" };
            self.err("X1006", pos, format!("value `{v}` cannot be used here: {why}"));
            return None;
        }
        self.types.get(&v).copied()
    }

    /// 使用一个值，并要求它是 `want` 类型。
    fn expect(&mut self, v: Value, want: MType, at: At, pos: Pos, what: &str) {
        if let Some(t) = self.use_(v, at, pos) {
            if t != want {
                self.err("X1004", pos, format!("{what} must be {want}, but `{v}` is {t}"));
            }
        }
    }

    /// 两个同类型的操作数，类型属于 `class`；返回这个类型。
    fn same(&mut self, a: Value, b: Value, at: At, pos: Pos, name: &str, class: Class) -> Option<MType> {
        let ta = self.one(a, at, pos, name, class);
        let tb = self.one(b, at, pos, name, class);
        match (ta, tb) {
            (Some(x), Some(y)) if x != y => {
                self.err("X1004", pos, format!("the two operands of `{name}` have different types: `{a}` is {x}, `{b}` is {y}"));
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
            self.err("X1004", pos, format!("an operand of `{name}` must be {}, but `{a}` is {t}", class.1));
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
                self.err("X1005", inst.pos, format!("this instruction has {} results, but {} are written", rs.len(), inst.results.len()));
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
                    self.err("X1004", pos, format!("the type of iconst must be an integer type, this is {ty}"));
                    return vec![None];
                }
                let bits = ty.bytes() * 8;
                let (min, max) = (-(1i128 << (bits - 1)), (1i128 << bits) - 1);
                if *value < min || *value > max {
                    self.err("X1012", pos, format!("{value} does not fit in {ty}"));
                }
                vec![Some(*ty)]
            }
            Op::Fconst { ty, value } => {
                if !ty.is_float() {
                    self.err("X1004", pos, format!("the type of fconst must be a float type, this is {ty}"));
                    return vec![None];
                }
                if *ty == F32 && value.is_finite() && !(*value as f32).is_finite() {
                    self.err("X1012", pos, format!("{value} does not fit in f32"));
                }
                vec![Some(*ty)]
            }
            Op::Null => vec![Some(Ptr)],
            Op::Data(n) => {
                if !u.data.iter().any(|d| &d.name == n) {
                    self.err("X1003", pos, format!("there is no data `@{n}`"));
                }
                vec![Some(Ptr)]
            }
            Op::Func(n) => {
                match u.func(n) {
                    Some(g) if g.kind.step_use() == Some(StepUse::Local) => {
                        self.err("X1009", pos, format!("the address of the step local function `@{n}` cannot be taken: it can only be called directly (13.1)"));
                    }
                    Some(_) => {}
                    None if u.externs.iter().any(|e| &e.name == n) => {}
                    None => self.err("X1003", pos, format!("there is no function `@{n}`")),
                }
                vec![Some(Ptr)]
            }
            Op::At { file, line } => {
                if u.version < Version::V0_2 {
                    self.err("X1013", pos, "`at` needs xir 0.2 (13.12)");
                } else if *file as usize >= u.sources.len() {
                    self.err("X1003", pos, format!("there is no source file number {file} (`source {file} \"path\"`)"));
                } else if *line == 0 {
                    self.err("X1012", pos, "line numbers start at 1");
                }
                vec![]
            }
            Op::Slot { align, .. } => {
                if !valid_align(*align) {
                    self.err("X1012", pos, format!("slot alignment {align} is invalid: it must be a power of 2 from 1 to 4096"));
                }
                vec![Some(Ptr)]
            }
            Op::Binary { op, a, b } => {
                use BinaryOp::*;
                let name = crate::names::name_of(crate::names::BINARY, op);
                match op {
                    Padd => {
                        self.expect(*a, Ptr, at, pos, "the first operand of padd");
                        self.expect(*b, I64, at, pos, "the second operand of padd");
                        vec![Some(Ptr)]
                    }
                    Pdiff => {
                        self.expect(*a, Ptr, at, pos, "an operand of pdiff");
                        self.expect(*b, Ptr, at, pos, "an operand of pdiff");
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
                        self.expect(*a, F32, at, pos, "the operand of fpromote");
                        vec![Some(F64)]
                    }
                    Fdemote => {
                        self.expect(*a, F64, at, pos, "the operand of fdemote");
                        vec![Some(F32)]
                    }
                    Ptoi => {
                        self.expect(*a, Ptr, at, pos, "the operand of ptoi");
                        vec![Some(I64)]
                    }
                    Itop => {
                        self.expect(*a, I64, at, pos, "the operand of itop");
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
                self.expect(*cond, I8, at, pos, "the condition of select");
                vec![self.same(*a, *b, at, pos, "select", ANY)]
            }
            Op::Load { ty, ptr, .. } => {
                self.expect(*ptr, Ptr, at, pos, "the address of load");
                vec![Some(*ty)]
            }
            Op::Store { value, ptr, .. } => {
                self.use_(*value, at, pos);
                self.expect(*ptr, Ptr, at, pos, "the address of store");
                vec![]
            }
            Op::Memcpy { dst, src, len } => {
                self.expect(*dst, Ptr, at, pos, "the target of memcpy");
                self.expect(*src, Ptr, at, pos, "the source of memcpy");
                self.expect(*len, I64, at, pos, "the length of memcpy");
                vec![]
            }
            Op::Memset { dst, byte, len } => {
                self.expect(*dst, Ptr, at, pos, "the target of memset");
                self.expect(*byte, I8, at, pos, "the byte of memset");
                self.expect(*len, I64, at, pos, "the length of memset");
                vec![]
            }
            Op::Memcmp { a, b, len } => {
                self.expect(*a, Ptr, at, pos, "an operand of memcmp");
                self.expect(*b, Ptr, at, pos, "an operand of memcmp");
                self.expect(*len, I64, at, pos, "the length of memcmp");
                vec![Some(I32)]
            }
            Op::Call { func, args } => {
                let (params, rets): (&[MType], &[MType]) = if let Some(g) = u.func(func) {
                    match g.kind.step_use() {
                        _ if g.kind == FuncKind::Local => {}
                        Some(StepUse::Local) if self.f.kind.is_step() => {}
                        Some(StepUse::Local) => {
                            self.err("X1009", pos, format!("only a step function can call a step function, and `@{func}` is a step local function (13.1)"));
                        }
                        _ => {
                            let also = if u.version >= Version::V0_2 { " (a step function can also call step local)" } else { "" };
                            self.err("X1009", pos, format!("`call` can only call a local or extern function{also}, but `@{func}` is of kind {}", kind_text(g.kind)));
                        }
                    }
                    (&g.params, &g.rets)
                } else if let Some(e) = u.externs.iter().find(|e| &e.name == func) {
                    (&e.params, &e.rets)
                } else {
                    self.err("X1003", pos, format!("there is no function `@{func}`"));
                    for a in args {
                        self.use_(*a, at, pos);
                    }
                    return vec![None; inst.results.len()];
                };
                self.args(args, params, at, pos, &format!("`@{func}`"));
                rets.iter().map(|t| Some(*t)).collect()
            }
            Op::CallPtr { params, rets, callee, args } => {
                self.expect(*callee, Ptr, at, pos, "the address of call_ptr");
                if let Some(name) = self.func_of.get(callee).copied() {
                    if let Some(g) = u.func(name) {
                        if g.kind != FuncKind::Local {
                            self.err("X1009", pos, format!("call_ptr can only call a local function, but `@{name}` is of kind {}", kind_text(g.kind)));
                        } else if &g.params != params || &g.rets != rets {
                            self.err("X1004", pos, format!("the signature in call_ptr differs from that of `@{name}`, ({}) -> ({})", sig(&g.params), sig(&g.rets)));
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
            self.err("X1005", pos, format!("{callee} needs {}, but has {} here", many(params.len(), "argument"), args.len()));
            for a in args {
                self.use_(*a, at, pos);
            }
            return;
        }
        for (i, (a, p)) in args.iter().zip(params).enumerate() {
            self.expect(*a, *p, at, pos, &format!("argument {} of {callee}", i + 1));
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
            self.err("X1004", pos, format!("the target of `{name}` must be {} type, this is {to}", to_class.1));
        }
        let from = self.one(a, at, pos, name, from_class);
        if let (Some(t), true) = (from, to_valid) {
            let bad = match op {
                Sext | Uext => (to.bytes() <= t.bytes()).then(|| format!("`{name}.{to}` extends a narrower integer to {to}, but `{a}` is {t}")),
                Itrunc => (to.bytes() >= t.bytes()).then(|| format!("`itrunc.{to}` cuts a wider integer down to {to}, but `{a}` is {t}")),
                Bitcast => (to.bytes() != t.bytes() || to.is_int() == t.is_int())
                    .then(|| format!("`bitcast.{to}` only converts between an integer and a float of the same size, but `{a}` is {t}")),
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
            self.expect(v, t, at, pos, &format!("argument {} of `{name}`", i + 1));
        }
        let u = self.v.u;
        match h {
            Host::Provide { key, .. } if !u.strand.iter().flat_map(|s| &s.gives).any(|g| &g.key == key) => {
                self.err("X1003", pos, format!("the strand header has no `give {key}`"));
            }
            Host::Call { target, .. } | Host::Act { target, .. } => {
                let want = if matches!(h, Host::Call { .. }) { MemberKind::Fn } else { MemberKind::Act };
                if let Some(m) = self.v.member(target, pos) {
                    if m.kind != want {
                        let msg = if want == MemberKind::Fn {
                            format!("`{target}` is an act member, so use host.act")
                        } else {
                            format!("`{target}` is a fn member, so use host.call")
                        };
                        self.err("X1004", pos, msg);
                    } else if self.is_many(&target.key) {
                        self.err("X1004", pos, format!("`{}` is many, so use host.many_call (7.9)", target.key));
                    } else if want == MemberKind::Act && !u.strand.iter().flat_map(|s| &s.acts).any(|a| a.key == target.key && a.name == target.name) {
                        self.err("X1011", pos, format!("`{target}` is not declared with `act {target}` in the strand header"));
                    }
                }
            }
            Host::Many { key } if !u.strand.iter().flat_map(|s| &s.needs).any(|n| &n.key == key) => {
                self.err("X1003", pos, format!("the strand header has no dependency key `{key}`"));
            }
            Host::Many { key } if !self.is_many(key) => {
                self.err("X1004", pos, format!("`need {key}` is not many, so `{name}` cannot be used (7.9)"));
            }
            Host::ManyCall { target, .. } => {
                if let Some(m) = self.v.member(target, pos) {
                    if m.kind != MemberKind::Fn {
                        self.err("X1004", pos, format!("`{target}` is an act member, but only fn members of a many dependency can be called (7.9)"));
                    } else if !self.is_many(&target.key) {
                        self.err("X1004", pos, format!("`need {}` is not many, so use host.call (7.9)", target.key));
                    }
                }
            }
            Host::FieldRead { target, .. } => {
                self.v.field(target, pos);
            }
            Host::Replace { keys, .. } => {
                for (i, k) in keys.iter().enumerate() {
                    if keys[..i].contains(k) {
                        self.err("X1004", pos, format!("`{name}` has the key `{k}` twice (7.7)"));
                        continue;
                    }
                    match u.strand.iter().flat_map(|s| &s.needs).find(|n| &n.key == k) {
                        None => self.err("X1003", pos, format!("the strand header has no dependency key `{k}`")),
                        Some(n) if n.membrane => self.err("X1004", pos, format!("`{k}` is a membrane, but `{name}` can only replace a strand that provides an interface (7.7)")),
                        Some(n) if !n.optional => self.err("X1004", pos, format!("`{k}` is a required dependency, but a key of `{name}` must be optional (7.7)")),
                        Some(_) => {}
                    }
                }
            }
            Host::FieldWait { target, .. } => {
                if let Some(f) = self.v.field(target, pos) {
                    if !u.is_scalar(&f.ty) {
                        self.err("X1004", pos, format!("`{name}` can only wait for a scalar field (an integer, a float, Bool, or a distinct of these), and `{target}` is not one (7.4)"));
                    }
                }
            }
            Host::FieldWrite { target, .. } => {
                if let Some(f) = self.v.field(target, pos) {
                    if f.access == Access::Read {
                        self.err("X1004", pos, format!("membrane field `{target}` is read-only"));
                    } else if !u.strand.iter().flat_map(|s| &s.writes).any(|w| w.key == target.key && w.name == target.name) {
                        self.err("X1011", pos, format!("`{target}` is not declared with `write {target}` in the strand header"));
                    }
                }
            }
            Host::State if u.library || u.test => {
                self.err("X1009", pos, "a library unit or test unit has no state area, so host.state cannot be used");
            }
            _ if h.is_test_op() && !u.test => {
                self.err("X1014", pos, format!("`{name}` can only be used in a test unit (14.2)"));
            }
            Host::TestWeave { target, .. } => {
                self.v.test_target(target, pos);
            }
            Host::TestTool { target, .. } | Host::TestDraft { target, .. } => {
                let draft = matches!(h, Host::TestDraft { .. });
                if let Some(t) = self.v.test_target(&target.key, pos) {
                    match t.tools.iter().find(|x| x.name == target.name) {
                        None => self.err("X1003", pos, format!("target `{}` does not declare the tool `{}`", t.name, target.name)),
                        Some(x) if x.ret.starts_with("Preview[") != draft => {
                            let why = if draft { "returns no draft, so use `host.tool`" } else { "returns a draft, so use `host.draft`" };
                            self.err("X1003", pos, format!("tool `{}` {why} (14.2)", target.name));
                        }
                        Some(_) => {}
                    }
                }
            }
            Host::TestServe { target, key, member, .. } => {
                if let Some(t) = self.v.test_target(target, pos) {
                    match t.gives.iter().find(|g| &g.key == key) {
                        None => self.err("X1003", pos, format!("target `{}` does not declare `give {key}`", t.name)),
                        Some(g) => {
                            if let Some(i) = u.iface(&g.iface) {
                                if i.member(member).is_none() {
                                    self.err("X1003", pos, format!("interface `{}` has no member `{member}`", i.name));
                                }
                            }
                        }
                    }
                }
            }
            Host::ExpectFail { id, .. } => {
                if !u.expects.iter().any(|e| e.id == *id) {
                    self.err("X1003", pos, format!("the unit has no `expect {id}`"));
                }
            }
            Host::Timer { .. } if !self.f.kind.is_step() => {
                self.err("X1009", pos, "host.timer can only be used in a step function");
            }
            Host::Timer { .. } if u.version >= Version::V0_2 => {
                self.err("X1009", pos, "a step function of xir 0.2 cannot use host.timer; to wait for some time use `host.sleep nanos, cell` (13.4)");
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
                self.err("X1013", pos, format!("`{name}` needs xir 0.2 (7.9)"));
            } else if matches!(h, Host::Plug { .. } | Host::Inserted) {
                self.err("X1013", pos, format!("`{name}` needs xir 0.2 (7.8)"));
            } else if matches!(h, Host::Replace { .. }) {
                self.err("X1013", pos, format!("`{name}` needs xir 0.2 (7.7)"));
            } else if h.cell().is_some() {
                self.err("X1013", pos, format!("`{name}` with a wait cell needs xir 0.2 (13.4)"));
            } else if matches!(h, Host::Hold | Host::HoldEnd) {
                self.err("X1013", pos, format!("`{name}` needs xir 0.2 (13.7)"));
            } else if matches!(h, Host::OwnerEnter | Host::OwnerNext { .. } | Host::OwnerLeave { .. } | Host::OwnerKeep { .. } | Host::OwnerUndo | Host::Fresh) {
                self.err("X1013", pos, format!("`{name}` needs xir 0.2 (7.1)"));
            } else if matches!(h, Host::Now | Host::Mono) {
                self.err("X1013", pos, format!("`{name}` needs xir 0.2 (7.3)"));
            } else if matches!(h, Host::FieldWait { .. }) {
                self.err("X1013", pos, format!("`{name}` needs xir 0.2 (7.4)"));
            } else if matches!(h, Host::Reweave { .. } | Host::ReweaveError { .. }) {
                self.err("X1013", pos, format!("`{name}` needs xir 0.2 (7.6)"));
            }
            return;
        }
        if !h.can_wait() {
            return;
        }
        let extra = if matches!(h, Host::Together { .. }) { "snap, cell" } else { "cell" };
        match (step, h.cell().is_some()) {
            (true, false) => {
                self.err("X1009", pos, format!("a step function of xir 0.2 needs the form with a wait cell: add `{extra}` at the end (13.4)"));
            }
            (false, true) if matches!(h, Host::Replace { .. } | Host::Plug { .. }) => {
                self.err("X1009", pos, format!("`{name}` can only be used in a step function, not in one of kind {} (7.7, 7.8)", kind_text(self.f.kind)));
            }
            (false, true) => {
                self.err("X1009", pos, format!("only a step function can use `{name}` with a wait cell; in a function of kind {} leave out `{extra}` (13.4)", kind_text(self.f.kind)));
            }
            (true, true) => {
                for (v, t) in h.operands() {
                    if t == MType::Ptr && self.from_slot.contains(&v) {
                        self.err("X1009", pos, format!("argument `{v}` of `{name}` comes from a slot, which is gone when the step function returns PENDING; keep it in the frame or under host.owner_call (13.4)"));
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
            None if u.externs.iter().any(|e| e.name == name) => "external".to_string(),
            None => return,
        };
        self.err("X1008", pos, format!("`{op}` needs a function of kind {}, but `@{name}` is {kind}", want.text(u.version)));
    }

    fn term(&mut self, bi: usize) {
        let f = self.f;
        let b = &f.blocks[bi];
        let at = (bi, b.insts.len() as i64);
        let pos = b.term_pos;
        match &b.term {
            Term::Jump(t) => self.target(t, at, pos),
            Term::Brif { cond, then, other } => {
                self.expect(*cond, MType::I8, at, pos, "the condition of brif");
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
                        self.err("X1002", pos, format!("duplicate case value {n} in switch"));
                    }
                    if let Some(t) = ty {
                        let bits = t.bytes() * 8;
                        if *n < -(1i128 << (bits - 1)) || *n > (1i128 << bits) - 1 {
                            self.err("X1012", pos, format!("case value {n} of switch does not fit in {t}"));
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
                    self.err("X1005", pos, format!("the function returns {}, but this return has {}", many(f.rets.len(), "value"), vs.len()));
                    for v in vs {
                        self.use_(*v, at, pos);
                    }
                } else {
                    for (i, (v, t)) in vs.iter().zip(&f.rets).enumerate() {
                        self.expect(*v, *t, at, pos, &format!("return value {}", i + 1));
                    }
                }
            }
            Term::Fail { text, len } => {
                self.expect(*text, MType::Ptr, at, pos, "the reason text of fail");
                self.expect(*len, MType::I64, at, pos, "the reason length of fail");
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
            self.err("X1005", pos, format!("block `{}` needs {}, but has {} here", t.block, many(params.len(), "argument"), t.args.len()));
            for a in &t.args {
                self.use_(*a, at, pos);
            }
            return;
        }
        for (a, (_, ty)) in t.args.iter().zip(params) {
            self.expect(*a, *ty, at, pos, &format!("an argument for the jump to `{}`", t.block));
        }
    }
}
