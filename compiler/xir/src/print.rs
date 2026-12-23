//! 把 XIR 打印成规范的文本格式（第 9 节）。打印的结果再读入，得到相同的数据结构。

use std::fmt::Write;

use crate::ir::*;
use crate::names::{name_of, BINARY, CONVERT, FCMP, ICMP, UNARY};

pub fn print(u: &Unit) -> String {
    let mut p = Printer { out: String::new() };
    p.unit(u);
    p.out
}

/// 字符串字面量（带引号和转义）。
pub fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn float(x: f64) -> String {
    if x.is_nan() {
        "nan".into()
    } else if x.is_infinite() {
        if x > 0.0 { "inf" } else { "-inf" }.into()
    } else {
        format!("{x:?}")
    }
}

fn types(ts: &[MType]) -> String {
    ts.iter().map(|t| t.name()).collect::<Vec<_>>().join(", ")
}

fn vals(vs: &[Value]) -> String {
    vs.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")
}

fn params(ps: &[(String, String)]) -> String {
    ps.iter().map(|(n, t)| format!("{n}: {}", quote(t))).collect::<Vec<_>>().join(", ")
}

fn target(t: &Target) -> String {
    if t.args.is_empty() {
        t.block.clone()
    } else {
        format!("{}({})", t.block, vals(&t.args))
    }
}

fn frame(f: Frame) -> String {
    format!("frame {} align {}", f.size, f.align)
}

struct Printer {
    out: String,
}

impl Printer {
    fn line(&mut self, indent: usize, s: &str) {
        for _ in 0..indent {
            self.out.push_str("    ");
        }
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn unit(&mut self, u: &Unit) {
        self.line(0, &format!("xir {}", u.version.text()));
        let kind = if u.library {
            " library"
        } else if u.test {
            " test"
        } else {
            ""
        };
        self.line(0, &format!("unit {}{kind}", quote(&u.name)));
        if !u.sources.is_empty() {
            self.out.push('\n');
        }
        for (i, s) in u.sources.iter().enumerate() {
            self.line(0, &format!("source {i} {}", quote(&s.path)));
        }
        for t in &u.types {
            self.out.push('\n');
            self.type_decl(t);
        }
        for i in &u.ifaces {
            self.out.push('\n');
            self.iface(i);
        }
        for m in &u.membranes {
            self.out.push('\n');
            self.membrane(m);
        }
        if !u.data.is_empty() {
            self.out.push('\n');
        }
        for d in &u.data {
            let body = match std::str::from_utf8(&d.bytes) {
                Ok(s) if d.text => quote(s),
                _ => format!("bytes \"{}\"", d.bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()),
            };
            self.line(0, &format!("data @{} = {body}", d.name));
        }
        if !u.externs.is_empty() {
            self.out.push('\n');
        }
        for e in &u.externs {
            self.line(0, &format!("extern func @{}({}) -> ({})", e.name, types(&e.params), types(&e.rets)));
        }
        if let Some(s) = &u.strand {
            self.out.push('\n');
            self.strand(s);
        }
        self.test_header(u);
        for f in &u.funcs {
            self.out.push('\n');
            self.func(f);
        }
    }

    /// 测试单元的头部（14.1）。
    fn test_header(&mut self, u: &Unit) {
        for t in &u.targets {
            self.out.push('\n');
            self.line(0, &format!("target {} {} {{", t.name, quote(&t.strand)));
            for tool in &t.tools {
                self.line(1, &format!("tool {}({}) -> {}", tool.name, params(&tool.params), quote(&tool.ret)));
            }
            for g in &t.gives {
                self.line(1, &format!("give {} {} @{}", g.key, quote(&g.iface), g.major));
            }
            self.line(0, "}");
        }
        if !u.tests.is_empty() {
            self.out.push('\n');
        }
        for t in &u.tests {
            self.line(0, &format!("test {} @{} at {}", quote(&t.desc), t.func, quote(&t.at)));
        }
        for e in &u.expects {
            self.line(0, &format!("expect {} at {} {} {{", e.id, quote(&e.at), quote(&e.source)));
            for s in &e.shows {
                self.line(1, &format!("show {} {} at {}", quote(&s.source), quote(&s.ty), s.offset));
            }
            self.line(0, "}");
        }
    }

    fn type_decl(&mut self, t: &TypeDecl) {
        let fields = |fs: &[FieldLayout]| fs.iter().map(|f| format!("{}: {} @{}", f.name, quote(&f.ty), f.offset)).collect::<Vec<_>>();
        match &t.kind {
            TypeKind::Distinct { base } => self.line(0, &format!("type {} distinct {}", quote(&t.name), quote(base))),
            TypeKind::Record { size, align, fields: fs } => {
                self.line(0, &format!("type {} record size {size} align {align} {{", quote(&t.name)));
                for f in fields(fs) {
                    self.line(1, &f);
                }
                self.line(0, "}");
            }
            TypeKind::Choice { size, align, variants } => {
                self.line(0, &format!("type {} choice size {size} align {align} {{", quote(&t.name)));
                for v in variants {
                    if v.fields.is_empty() {
                        self.line(1, &v.name);
                    } else {
                        self.line(1, &format!("{}({})", v.name, fields(&v.fields).join(", ")));
                    }
                }
                self.line(0, "}");
            }
        }
    }

    fn iface(&mut self, i: &Iface) {
        let remote = if i.remote { " remote" } else { "" };
        self.line(0, &format!("iface {} @{}{remote} {{", quote(&i.name), i.major));
        for m in &i.members {
            let kw = match m.kind {
                MemberKind::Fn => "fn",
                MemberKind::Act => "act",
            };
            let mut s = format!("{kw} {}({}) -> {}", m.name, params(&m.params), quote(&m.ret));
            match (m.pay, m.fire) {
                (true, true) => s.push_str(" uses pay, fire"),
                (true, false) => s.push_str(" uses pay"),
                (false, true) => s.push_str(" uses fire"),
                (false, false) => {}
            }
            if m.commutes {
                s.push_str(" commutes");
            }
            self.line(1, &s);
        }
        self.line(0, "}");
    }

    fn membrane(&mut self, m: &Membrane) {
        self.line(0, &format!("membrane {} @{} {{", quote(&m.name), m.major));
        self.line(1, &format!("from shared {}", quote(&m.source)));
        for f in &m.fields {
            let acc = match f.access {
                Access::Read => "read",
                Access::Write => "write",
                Access::WriteLayered => "write layered",
            };
            self.line(1, &format!("field {}: {} at 0x{:02x} {acc}", f.name, quote(&f.ty), f.offset));
        }
        self.line(0, "}");
    }

    fn strand(&mut self, s: &Strand) {
        self.line(0, &format!("strand {} @{} {{", quote(&s.name), s.version));
        self.line(1, &format!("state size {} align {}", s.state.size, s.state.align));
        if s.stateless {
            self.line(1, "stateless");
        }
        for n in &s.needs {
            let mem = if n.membrane { "membrane " } else { "" };
            let opt = match (n.optional, n.many) {
                (false, false) => "",
                (true, false) => " optional",
                (false, true) => " many",
                (true, true) => " optional many",
            };
            self.line(1, &format!("need {} {mem}{} @{}{opt}", n.key, quote(&n.target), n.major));
        }
        for g in &s.gives {
            let many = if g.many { " many" } else { "" };
            self.line(1, &format!("give {} {} @{}{many}", g.key, quote(&g.iface), g.major));
        }
        if let Some(w) = &s.weave {
            self.line(1, &format!("weave @{} {}", w.func, frame(w.frame)));
        }
        for d in &s.durings {
            self.line(1, &format!("during {} @{} {}", d.path.join(" "), d.func, frame(d.frame)));
        }
        for t in &s.tools {
            let imp = match &t.imp {
                ToolImpl::Entry(f) => format!("entry @{f}"),
                ToolImpl::Preview { draft, apply } => format!("draft @{draft} apply @{apply}"),
            };
            self.line(1, &format!("tool {}({}) -> {} {imp}", t.name, params(&t.params), quote(&t.ret)));
        }
        for a in &s.acts {
            self.line(1, &format!("act {a}"));
        }
        for w in &s.writes {
            self.line(1, &format!("write {w}"));
        }
        for k in &s.keeps {
            self.line(
                1,
                &format!("keep {} {} at {} flag {} shape {} out @{} in @{}", k.name, quote(&k.ty), k.at, k.flag, quote(&k.shape), k.out, k.inp),
            );
        }
        for m in &s.migrates {
            self.line(1, &format!("migrate {} shape {} @{}", m.keep, quote(&m.shape), m.func));
        }
        for f in &s.fields {
            self.line(1, &format!("field {} {} at {}", f.name, quote(&f.ty), f.at));
        }
        for n in &s.nets {
            self.line(1, &format!("net {}", quote(&n.pattern)));
        }
        for k in &s.keys {
            self.line(1, &format!("key {}", quote(&k.name)));
        }
        for l in &s.listens {
            self.line(1, &format!("listen {} {}", quote(&l.addr), l.key));
        }
        self.line(0, "}");
    }

    fn func(&mut self, f: &Func) {
        let kind = match f.kind {
            FuncKind::Local => String::new(),
            FuncKind::StepWith(sp) => {
                let mut k = " step".to_string();
                if let Some(w) = sp.purpose.word() {
                    k.push(' ');
                    k.push_str(w);
                }
                if let Some(fr) = sp.frame {
                    k.push(' ');
                    k.push_str(&frame(fr));
                }
                k
            }
            k => format!(" {}", k.name()),
        };
        self.line(0, &format!("func @{}({}) -> ({}){kind} {{", f.name, types(&f.params), types(&f.rets)));
        for b in &f.blocks {
            if b.params.is_empty() {
                self.line(0, &format!("{}:", b.name));
            } else {
                let ps = b.params.iter().map(|(v, t)| format!("{v}: {t}")).collect::<Vec<_>>().join(", ");
                self.line(0, &format!("{}({ps}):", b.name));
            }
            for i in &b.insts {
                let s = inst(i);
                self.line(1, &s);
            }
            let s = term(&b.term);
            self.line(1, &s);
        }
        self.line(0, "}");
    }
}

pub fn inst(i: &Inst) -> String {
    let mut s = String::new();
    if !i.results.is_empty() {
        s.push_str(&vals(&i.results));
        s.push_str(" = ");
    }
    s.push_str(&op(&i.op));
    s
}

pub fn op(o: &Op) -> String {
    match o {
        Op::Iconst { ty, value } => format!("iconst.{ty} {value}"),
        Op::Fconst { ty, value } => format!("fconst.{ty} {}", float(*value)),
        Op::Null => "null".into(),
        Op::Data(n) => format!("data @{n}"),
        Op::Func(n) => format!("func @{n}"),
        Op::Slot { size, align } => format!("slot {size}, {align}"),
        Op::At { file, line } => format!("at {file} {line}"),
        Op::Binary { op, a, b } => format!("{} {a}, {b}", name_of(BINARY, op)),
        Op::Unary { op, a } => format!("{} {a}", name_of(UNARY, op)),
        Op::Convert { op, to, a } => format!("{}.{to} {a}", name_of(CONVERT, op)),
        Op::Icmp { cond, a, b } => format!("{} {a}, {b}", name_of(ICMP, cond)),
        Op::Fcmp { cond, a, b } => format!("{} {a}, {b}", name_of(FCMP, cond)),
        Op::Select { cond, a, b } => format!("select {cond}, {a}, {b}"),
        Op::Load { ty, ptr, offset } => format!("load.{ty} {ptr}, {offset}"),
        Op::Store { value, ptr, offset } => format!("store {value}, {ptr}, {offset}"),
        Op::Memcpy { dst, src, len } => format!("memcpy {dst}, {src}, {len}"),
        Op::Memset { dst, byte, len } => format!("memset {dst}, {byte}, {len}"),
        Op::Memcmp { a, b, len } => format!("memcmp {a}, {b}, {len}"),
        Op::Call { func, args } => format!("call @{func}({})", vals(args)),
        Op::CallPtr { params, rets, callee, args } => {
            format!("call_ptr ({}) -> ({}) {callee}({})", types(params), types(rets), vals(args))
        }
        Op::Host(h) => host(h),
    }
}

fn host(h: &Host) -> String {
    let name = h.name();
    match h {
        Host::Provide { key, value } => format!("{name} {key}, {value}"),
        Host::Many { key } => format!("{name} {key}"),
        Host::Replace { keys, paths, out, cell } => format!("{name} [{}], {paths}, {out}, {cell}", keys.join(", ")),
        Host::Plug { inserts, texts, out, cell } => {
            let ops: Vec<&str> = inserts.iter().map(|i| if *i { "insert" } else { "retire" }).collect();
            format!("{name} [{}], {texts}, {out}, {cell}", ops.join(", "))
        }
        Host::Call { target, args, ret, cell } | Host::Act { target, args, ret, cell } => match cell {
            Some(c) => format!("{name} {target}, {args}, {ret}, {c}"),
            None => format!("{name} {target}, {args}, {ret}"),
        },
        Host::FieldRead { target, dst: v } | Host::FieldWrite { target, src: v } => format!("{name} {target}, {v}"),
        Host::FieldWait { target, old, nanos, dst, cell } => match cell {
            Some(c) => format!("{name} {target}, {old}, {nanos}, {dst}, {c}"),
            None => format!("{name} {target}, {old}, {nanos}, {dst}"),
        },
        Host::TestWeave { target, key, out, cell } => {
            let key = key.iter().map(|k| format!(" as {k}")).collect::<String>();
            let cell = cell.iter().map(|c| format!(", {c}")).collect::<String>();
            format!("{name} {target}{key}, {out}{cell}")
        }
        Host::ManyCall { target, who: handle, args, ret, cell } | Host::TestTool { target, handle, args, ret, cell } => match cell {
            Some(c) => format!("{name} {target}, {handle}, {args}, {ret}, {c}"),
            None => format!("{name} {target}, {handle}, {args}, {ret}"),
        },
        Host::TestDraft { target, handle, args, ret, id, cell } => {
            let cell = cell.iter().map(|c| format!(", {c}")).collect::<String>();
            format!("{name} {target}, {handle}, {args}, {ret}, {id}{cell}")
        }
        Host::TestServe { target, key, member, handle, args, ret, cell } => match cell {
            Some(c) => format!("{name} {target}.{key}.{member}, {handle}, {args}, {ret}, {c}"),
            None => format!("{name} {target}.{key}.{member}, {handle}, {args}, {ret}"),
        },
        Host::ExpectFail { id, vals } => format!("{name} {id}, {vals}"),
        _ => {
            let ops: Vec<Value> = h.operands().into_iter().map(|(v, _)| v).collect();
            if ops.is_empty() {
                name.to_string()
            } else {
                format!("{name} {}", vals(&ops))
            }
        }
    }
}

pub fn term(t: &Term) -> String {
    match t {
        Term::Jump(t) => format!("jump {}", target(t)),
        Term::Brif { cond, then, other } => format!("brif {cond}, {}, {}", target(then), target(other)),
        Term::Switch { value, default, cases } => {
            let cs = cases.iter().map(|(n, t)| format!("{n}: {}", target(t))).collect::<Vec<_>>().join(", ");
            format!("switch {value}, {}, [{cs}]", target(default))
        }
        Term::Return(vs) => {
            if vs.is_empty() {
                "return".into()
            } else {
                format!("return {}", vals(vs))
            }
        }
        Term::Fail { text, len } => format!("fail {text}, {len}"),
        Term::Cancel => "cancel".into(),
    }
}
