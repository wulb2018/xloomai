//! 测试单元（spec/xir.md 第 14 节、testing.md 第 7 节）：每个有测试文件的模块一个 `unit "模块.tests" test`。
//!
//! 每个 `test` 块编译成一个 `step call` 函数（strand.rs 的 `lower_test`）。测试里的 `weave`、用句柄调用工具、
//! `h.键.成员(...)`、`std.testing` 的 `call_raw`、`approve_raw`、`remove`，以及 `expect` 不成立，降级成测试用的宿主操作（14.2）。
//! 用到的线、工具、`give` 键边降级边记下，最后写成单元头部的 `target` 块。

use std::collections::BTreeMap;

use x_sema::check::Signature;
use x_sema::load::FileId;
use x_sema::ty::{Ty, TypeId};
use x_sema::typed::{key, Ref};
use x_sema::waits::Changes;
use x_syntax::ast::{Arg, BinOp, Expr, ExprKind, Ident, ItemKind, MemberKind, StrSeg, UnOp};
use x_xir::{Host, KeyRef, MType, Op, Term, Value};

use crate::body::{Fl, Val, V};
use crate::cx::Cx;
use crate::layout::Shape;

/// 测试单元的头部：降级测试时一边降级一边收集（14.1）。
#[derive(Default)]
pub struct TestCx {
    pub targets: Vec<x_xir::TestTarget>,
    /// 用到的线：全名 → `targets` 里的序号。
    by_strand: BTreeMap<String, usize>,
    /// `target` 块里 `give` 的接口和主版本（要在单元里声明）。
    pub ifaces: Vec<(TypeId, u64)>,
    pub expects: Vec<x_xir::Expect>,
    /// 要写进类型表的类型：工具的签名、`show` 的类型。
    pub types: Vec<Ty>,
}

/// 一个模块的测试单元：`files` 是这个模块的测试文件。单元名已经在 `cx` 里（`模块.tests`）。
pub fn lower_tests(cx: &mut Cx, files: &[FileId]) {
    cx.unit.test = true;
    cx.tc = Some(TestCx::default());
    let base = cx.unit.name.clone();
    let w = cx.w;
    let mut decls = Vec::new();
    for &f in files {
        let Some(ast) = &w.files[f].ast else { continue };
        for item in &ast.items {
            let ItemKind::Test(t) = &item.kind else { continue };
            cx.file = f;
            let name = format!("{base}.{}", decls.len());
            crate::strand::lower_test(cx, &name, &t.body);
            let at = format!("{}:{}:{}", w.disp(&w.files[f].path), item.pos.line, item.pos.col);
            decls.push(x_xir::TestDecl { desc: t.desc.clone(), func: name, at, pos: x_xir::Pos::default() });
        }
    }
    // 测试调用的函数（测试文件里的辅助函数、`std.testing.call_json` 等）也可能用句柄调用工具：降级完再收头部。
    crate::strand::drain(cx);
    let tc = cx.tc.take().unwrap_or_default();
    let mut types = tc.types;
    let mut ifaces = BTreeMap::new();
    for (iid, major) in &tc.ifaces {
        crate::strand::iface_decl(cx, iid, *major, &mut ifaces, &mut types);
    }
    cx.unit.types = crate::strand::type_table(cx, &types);
    cx.unit.ifaces = ifaces.into_values().collect();
    cx.unit.targets = tc.targets;
    cx.unit.tests = decls;
    cx.unit.expects = tc.expects;
}

impl Cx<'_, '_, '_> {
    /// `weave` 用到的线在单元里的名字（`t0`、`t1`…）：第一次用到时加一个 `target` 块。
    fn target(&mut self, id: &TypeId) -> String {
        let full = self.tys.full(id);
        let tc = self.tc.get_or_insert_with(TestCx::default);
        if let Some(&i) = tc.by_strand.get(&full) {
            return tc.targets[i].name.clone();
        }
        let name = format!("t{}", tc.targets.len());
        tc.by_strand.insert(full.clone(), tc.targets.len());
        tc.targets.push(x_xir::TestTarget { name: name.clone(), strand: full, ..x_xir::TestTarget::default() });
        name
    }

    fn target_mut(&mut self, name: &str) -> Option<&mut x_xir::TestTarget> {
        self.tc.as_mut()?.targets.iter_mut().find(|t| t.name == name)
    }

    /// 线的工具：记进它的 `target` 块，返回 `target` 的名字和工具的签名。
    fn target_tool(&mut self, id: &TypeId, tool: &str) -> Option<(String, Signature)> {
        let t = self.target(id);
        let d = self.tys.q.def(id.m, &id.name)?;
        let ItemKind::Strand(s) = self.tys.q.item(&d) else { return None };
        let m = s.members.iter().find(|m| matches!(&m.kind, MemberKind::Tool(x) if x.name.name == tool))?;
        let sig = self.tys.q.member_sig(d.file, &m.kind);
        let params: Vec<(String, String)> = sig.params.iter().map(|(n, ty)| (n.clone(), self.tys.canon(ty))).collect();
        let ret = self.tys.canon(&sig.ret);
        let types: Vec<Ty> = sig.params.iter().map(|(_, ty)| ty.clone()).chain(std::iter::once(sig.ret.clone())).collect();
        if let Some(tc) = self.tc.as_mut() {
            tc.types.extend(types);
        }
        let tt = self.target_mut(&t)?;
        if !tt.tools.iter().any(|x| x.name == tool) {
            tt.tools.push(x_xir::TargetTool { name: tool.to_string(), params, ret, pos: x_xir::Pos::default() });
        }
        Some((t, sig))
    }

    /// 线 `give` 的键：记进它的 `target` 块，返回 `target` 的名字。
    fn target_give(&mut self, id: &TypeId, give_key: &str) -> Option<String> {
        let t = self.target(id);
        let d = self.tys.q.def(id.m, &id.name)?;
        let ItemKind::Strand(s) = self.tys.q.item(&d) else { return None };
        let g = s.members.iter().find_map(|m| match &m.kind {
            MemberKind::Give(g) if g.key.name == give_key => Some(g),
            _ => None,
        })?;
        let Ty::Iface(iid) = self.tys.q.iface_ref(d.file, &g.iface) else { return None };
        let major = g.iface.major;
        let iface = self.tys.full(&iid);
        if let Some(tc) = self.tc.as_mut() {
            if !tc.ifaces.iter().any(|(i, _)| *i == iid) {
                tc.ifaces.push((iid, major));
            }
        }
        let tt = self.target_mut(&t)?;
        if !tt.gives.iter().any(|x| x.key == give_key) {
            tt.gives.push(x_xir::Give { key: give_key.to_string(), iface, major: major as u32, many: false, pos: x_xir::Pos::default() });
        }
        Some(t)
    }
}

impl Fl<'_, '_, '_, '_> {
    /// 测试用的会等待的宿主操作：状态机里用等待格，别处阻塞地等；结果不是 0 时 `cancel`（宿主已经记下原因）。
    fn test_wait(&mut self, make: impl FnOnce(Option<Value>) -> Host) {
        let r = if self.stepping.is_some() { self.wait_host(3, |c| make(Some(c))) } else { self.b.host1(make(None)) };
        self.b.cancel_unless_zero(r);
    }

    fn not_test(&mut self, e: &Expr, what: &str, ty: &Ty) -> Option<V> {
        if self.cx.tc.is_some() {
            return None;
        }
        Some(self.unsupported(e.pos, &format!("{what}只能写在测试里（testing.md 第 3 节）"), ty))
    }

    /// `weave 线 [as 键]`：`host.weave`，结果是句柄。
    pub fn weave_expr(&mut self, e: &Expr, key: Option<&Ident>, ty: &Ty) -> V {
        if let Some(v) = self.not_test(e, "`weave`", ty) {
            return v;
        }
        let Ty::Handle(id) = ty else { return self.dummy(ty) };
        let target = self.cx.target(id);
        let out = self.b.slot(8, 8);
        let key = key.map(|k| k.name.clone());
        self.test_wait(|cell| Host::TestWeave { target, key, out, cell });
        let h = self.b.load(MType::I64, out, 0);
        V::fresh(Val::S(h))
    }

    /// `h.工具(参数)`：参数记录同工具的入口（xir.md 8.2），`host.tool`。返回 `Preview` 的工具只出草稿，
    /// `host.draft`，结果是 `testing.Draft[T]`。
    pub fn call_tool(&mut self, e: &Expr, callee: &Expr, strand: &TypeId, name: &str, args: &[Arg], ty: &Ty) -> V {
        if let Some(v) = self.not_test(e, "用句柄调用工具", ty) {
            return v;
        }
        let ExprKind::Field { base, .. } = &callee.kind else { return self.dummy(ty) };
        let Some((t, sig)) = self.cx.target_tool(strand, name) else { return self.dummy(ty) };
        let Val::S(h) = self.expr(base).v else { return self.dummy(ty) };
        let draft = matches!(sig.ret, Ty::Preview(_));
        let (size, align, offs) = self.arg_record(&sig.params);
        // 提交草稿时宿主还要用参数记录，所以放在测试的临时主人名下，里面可以改的部分另做一份。
        let rec = if draft {
            let o = self.b.host1(Host::OwnerCall);
            self.b.alloc(o, size.max(1), align)
        } else {
            self.b.slot(size.max(1), align)
        };
        let vals = self.args(args, &sig.params, &Changes { waits: true, ..Default::default() });
        for (i, (_, pt)) in sig.params.iter().enumerate() {
            let v = if draft { self.owned(vals[i], pt) } else { vals[i].v };
            let a = self.b.padd(rec, offs[i] as i64);
            self.store_val(a, v, pt);
        }
        let ri = self.cx.tys.info(&sig.ret);
        let ret = if ri.size() == 0 { self.b.null() } else { self.b.slot(ri.size(), ri.align()) };
        let target = KeyRef { key: t, name: name.to_string(), pos: x_xir::Pos::default() };
        if draft {
            let id = self.b.slot(8, 8);
            self.test_wait(|cell| Host::TestDraft { target, handle: h, args: rec, ret, id, cell });
            let v = self.load_val(ret, &sig.ret);
            let v = self.owned(V { v, place: true, fresh: false }, &sig.ret);
            let n = self.b.load(MType::I64, id, 0);
            let di = self.cx.tys.info(ty);
            let Shape::Record(fs) = &di.shape else { return self.dummy(ty) };
            let (value, number) = (fs[0].off as i64, fs[1].off as i64);
            let d = self.b.slot(di.size(), di.align());
            let a = self.b.padd(d, value);
            self.store_val(a, v, &sig.ret);
            self.b.store(n, d, number);
            return V::fresh(Val::M(d));
        }
        self.test_wait(|cell| Host::TestTool { target, handle: h, args: rec, ret, cell });
        let v = self.load_val(ret, &sig.ret);
        let v = if self.cx.tys.has_heap(&sig.ret) { self.clone_val(v, &sig.ret) } else { v };
        V::fresh(v)
    }

    /// `h.键.成员(参数)`：`host.serve`。`act` 的参数记录和返回槽放在测试的临时主人名下，宿主撤销时还要用。
    #[allow(clippy::too_many_arguments)]
    pub fn serve(&mut self, e: &Expr, hb: &Expr, strand: &TypeId, give_key: &str, iface: &TypeId, name: &str, args: &[Arg], ty: &Ty) -> V {
        if let Some(v) = self.not_test(e, "`h.键.成员(...)`", ty) {
            return v;
        }
        let Some(t) = self.cx.target_give(strand, give_key) else { return self.dummy(ty) };
        let members = self.cx.tys.q.iface_members(iface);
        let Some((_, sig)) = members.into_iter().find(|(n, _)| n == name) else { return self.dummy(ty) };
        let Val::S(h) = self.expr(hb).v else { return self.dummy(ty) };
        let (size, align, offs) = self.arg_record(&sig.params);
        let ri = self.cx.tys.info(&sig.ret);
        let (rec, ret) = if sig.act {
            let o = self.b.host1(Host::OwnerCall);
            (self.b.alloc(o, size.max(1), align), self.b.alloc(o, ri.size().max(1), ri.align()))
        } else {
            let rec = self.b.slot(size.max(1), align);
            let ret = if ri.size() == 0 { self.b.null() } else { self.b.slot(ri.size(), ri.align()) };
            (rec, ret)
        };
        let vals = self.args(args, &sig.params, &Changes { waits: true, ..Default::default() });
        for (i, (_, pt)) in sig.params.iter().enumerate() {
            // `act` 撤销时还要用参数：测试后来改了自己的变量也不能影响它。
            let v = if sig.act { self.owned(vals[i], pt) } else { vals[i].v };
            let a = self.b.padd(rec, offs[i] as i64);
            self.store_val(a, v, pt);
        }
        let (key_s, member) = (give_key.to_string(), name.to_string());
        self.test_wait(|cell| Host::TestServe { target: t, key: key_s, member, handle: h, args: rec, ret, cell });
        let v = self.load_val(ret, &sig.ret);
        let v = if self.cx.tys.has_heap(&sig.ret) { self.clone_val(v, &sig.ret) } else { v };
        V::fresh(v)
    }

    /// `std.testing` 的原生函数（std/x/testing.x）：`remove` 是 `host.remove`，`call_raw` 是 `host.tool_json`，
    /// `approve_raw` 是 `host.approve`。
    pub fn testing_native(&mut self, e_pos: x_syntax::ast::Pos, fname: &str, vals: Vec<V>, ty: &Ty) -> V {
        if self.cx.tc.is_none() {
            return self.unsupported(e_pos, "`std.testing` 只能用在测试里", ty);
        }
        match (fname, vals.as_slice()) {
            ("remove", [h]) => {
                let Val::S(handle) = h.v else { return self.dummy(ty) };
                self.test_wait(|cell| Host::TestRemove { handle, cell });
                V::z()
            }
            ("call_raw", [h, n, a]) => {
                let Val::S(handle) = h.v else { return self.dummy(ty) };
                let name = self.to_mem(n.v, &Ty::Str);
                let args = self.to_mem(a.v, &Ty::Str);
                // { status: I64 @0, text: String @8 }（xir.md 14.2）。
                let ret = self.b.slot(24, 8);
                self.test_wait(|cell| Host::TestToolJson { handle, name, args, ret, cell });
                V::fresh(Val::M(ret))
            }
            ("approve_raw", [id]) => {
                let Val::S(id) = id.v else { return self.dummy(ty) };
                let ret = self.b.slot(24, 8);
                self.test_wait(|cell| Host::TestApprove { id, ret, cell });
                V::fresh(Val::M(ret))
            }
            _ => self.unsupported(e_pos, &format!("`testing.{fname}`"), ty),
        }
    }

    /// `expect 条件`：顶层的 `and` 拆开，每一项一个 `expect` 编号；不成立时把要显示的值放进值记录，
    /// `host.expect_fail`，然后 `cancel`（xir.md 14.3、testing.md 第 2 节）。
    pub fn expect_stmt(&mut self, cond: &Expr) {
        let mut parts = Vec::new();
        split(cond, BinOp::And, &mut parts);
        for p in parts {
            self.expect_part(p);
        }
    }

    fn expect_part(&mut self, e: &Expr) {
        let mut shows: Vec<(String, Val, Ty)> = Vec::new();
        let ok = self.b.blk("expected");
        let bad = self.b.blk("unexpected");
        let inner = strip(e);
        match &inner.kind {
            ExprKind::Binary { op, lhs, rhs } if is_cmp(*op) => {
                let c = self.capture_cmp(*op, lhs, rhs, &mut shows);
                self.b.brif(c, ok, &[], bad, &[]);
            }
            ExprKind::Binary { op: BinOp::Or, .. } => {
                let mut items = Vec::new();
                split(inner, BinOp::Or, &mut items);
                let n = items.len();
                for (i, it) in items.into_iter().enumerate() {
                    let c = match &strip(it).kind {
                        ExprKind::Binary { op, lhs, rhs } if is_cmp(*op) => self.capture_cmp(*op, lhs, rhs, &mut shows),
                        _ => self.cond(it),
                    };
                    if i + 1 == n {
                        self.b.brif(c, ok, &[], bad, &[]);
                    } else {
                        let next = self.b.blk("or");
                        self.b.brif(c, ok, &[], next, &[]);
                        self.b.switch_to(next);
                    }
                }
            }
            ExprKind::Unary { op: UnOp::Not, operand } if matches!(&strip(operand).kind, ExprKind::Binary { op, .. } if is_cmp(*op)) => {
                let ExprKind::Binary { op, lhs, rhs } = &strip(operand).kind else { return };
                let c = self.capture_cmp(*op, lhs, rhs, &mut shows);
                self.b.brif(c, bad, &[], ok, &[]);
            }
            _ => {
                let c = self.cond(inner);
                self.b.brif(c, ok, &[], bad, &[]);
            }
        }
        // 不成立：值记录（布局按 xir.md 第 3 节）。
        self.b.switch_to(bad);
        let lays: Vec<_> = shows.iter().map(|(_, _, t)| self.cx.tys.info(t).lay).collect();
        let (offs, rl) = x_xir::xtype::record(&lays);
        let rec = self.b.slot(rl.size.max(1), rl.align.max(1));
        for ((_, v, t), off) in shows.iter().zip(&offs) {
            let a = self.b.padd(rec, *off as i64);
            self.store_val(a, *v, t);
        }
        let Some(tc) = self.cx.tc.as_ref() else { return };
        let id = tc.expects.len() as u64;
        self.b.op0(Op::Host(Host::ExpectFail { id, vals: rec }));
        self.b.term_dead(Term::Cancel);
        self.b.switch_to(ok);

        let w = self.cx.w;
        let at = format!("{}:{}:{}", w.disp(&w.files[self.cx.file].path), e.pos.line, e.pos.col);
        let show_list: Vec<x_xir::Show> = shows
            .iter()
            .zip(&offs)
            .map(|((s, _, t), off)| x_xir::Show { source: s.clone(), ty: self.cx.tys.canon(t), offset: *off, pos: x_xir::Pos::default() })
            .collect();
        let Some(tc) = self.cx.tc.as_mut() else { return };
        tc.types.extend(shows.into_iter().map(|(_, _, t)| t));
        tc.expects.push(x_xir::Expect { id, at, source: text(inner), shows: show_list, pos: x_xir::Pos::default() });
    }

    /// 比较，并记下两边要显示的值（字面量、常量、不能显示的类型除外；同一段源码只记一次）。
    fn capture_cmp(&mut self, op: BinOp, l: &Expr, r: &Expr, shows: &mut Vec<(String, Val, Ty)>) -> Value {
        let ot = self.ty_of(l);
        let lv = self.expr(l);
        let rv = self.expr(r);
        for (x, v) in [(l, lv.v), (r, rv.v)] {
            let t = self.ty_of(x);
            if self.is_constant(x) || !showable(&t) {
                continue;
            }
            let s = text(strip(x));
            if !shows.iter().any(|(y, _, _)| *y == s) {
                shows.push((s, v, t));
            }
        }
        let st = self.cx.tys.strip(&ot);
        match op {
            BinOp::Eq | BinOp::Ne => {
                let e = self.equal(lv.v, rv.v, &ot);
                if op == BinOp::Eq {
                    return e;
                }
                let z = self.b.i8(0);
                self.b.icmp(x_xir::IntCC::Eq, e, z)
            }
            _ => self.order(op, lv.v, rv.v, &st),
        }
    }

    /// 字面量和常量：不显示（testing.md 第 2 节）。
    fn is_constant(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Qty { .. } | ExprKind::Char(_) | ExprKind::Bool(_) => true,
            ExprKind::Str(segs) => segs.iter().all(|s| matches!(s, StrSeg::Lit(_))),
            ExprKind::Paren(x) => self.is_constant(x),
            ExprKind::Unary { op: UnOp::Neg, operand } => self.is_constant(operand),
            ExprKind::Name(_) | ExprKind::Field { .. } => {
                matches!(self.cx.typed.refs.get(&key(e)), Some(Ref::Const { .. } | Ref::Variant { .. } | Ref::None))
            }
            _ => false,
        }
    }
}

/// 能放进值记录、按 JSON 显示的类型：句柄、接口、函数等不行（agent.md 第 2 节）。
fn showable(t: &Ty) -> bool {
    !matches!(t, Ty::Handle(_) | Ty::Iface(_) | Ty::Membrane(_) | Ty::Strand(_) | Ty::Func(..) | Ty::Unknown | Ty::Never | Ty::Unit | Ty::Var(_) | Ty::Param(_))
}

fn is_cmp(op: BinOp) -> bool {
    matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
}

fn strip(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Paren(x) => strip(x),
        _ => e,
    }
}

/// 把 `a op b op c` 拆成各项（括号里的不拆）。
fn split<'e>(e: &'e Expr, op: BinOp, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Binary { op: o, lhs, rhs } if *o == op => {
            split(lhs, op, out);
            split(rhs, op, out);
        }
        _ => out.push(e),
    }
}

/// 表达式的源码，用来在 `expect` 失败时显示（按规范的写法重新写出，空格可能和原文不同）。
pub fn text(e: &Expr) -> String {
    let list = |xs: &[Expr]| xs.iter().map(text).collect::<Vec<_>>().join(", ");
    match &e.kind {
        ExprKind::Int(s) | ExprKind::Float(s) => s.clone(),
        ExprKind::Qty { num, unit } => format!("{num}{unit}"),
        ExprKind::Str(segs) => {
            let mut s = String::from("\"");
            for seg in segs {
                match seg {
                    StrSeg::Lit(l) => {
                        for c in l.chars() {
                            match c {
                                '"' => s.push_str("\\\""),
                                '\\' => s.push_str("\\\\"),
                                '\n' => s.push_str("\\n"),
                                '\t' => s.push_str("\\t"),
                                '\r' => s.push_str("\\r"),
                                c => s.push(c),
                            }
                        }
                    }
                    StrSeg::Interp(x) => {
                        s.push_str("\\{");
                        s.push_str(&text(x));
                        s.push('}');
                    }
                }
            }
            s.push('"');
            s
        }
        ExprKind::Char(c) => match c {
            '\'' => "'\\''".into(),
            '\\' => "'\\\\'".into(),
            '\n' => "'\\n'".into(),
            '\t' => "'\\t'".into(),
            c => format!("'{c}'"),
        },
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::SelfRef => "self".into(),
        ExprKind::Name(n) => n.clone(),
        ExprKind::Paren(x) => format!("({})", text(x)),
        ExprKind::List(xs) => format!("[{}]", list(xs)),
        ExprKind::Record { ty, fields } => {
            let ty = ty.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(".");
            let fs = fields.iter().map(|(n, x)| format!("{}: {}", n.name, text(x))).collect::<Vec<_>>().join(", ");
            format!("{ty} {{ {fs} }}")
        }
        ExprKind::Lambda { params, body } => {
            format!("|{}| {}", params.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", "), text(body))
        }
        ExprKind::Match { scrutinee, .. } => format!("match {} {{ … }}", text(scrutinee)),
        ExprKind::Field { base, name } => format!("{}.{}", text(base), name.name),
        ExprKind::Call { callee, args } => {
            let a = args
                .iter()
                .map(|a| match &a.name {
                    Some(n) => format!("{}: {}", n.name, text(&a.value)),
                    None => text(&a.value),
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("{}({a})", text(callee))
        }
        ExprKind::Index { base, args } => format!("{}[{}]", text(base), list(args)),
        ExprKind::Try { inner, context } => match context {
            Some(c) => format!("{} ? {}", text(inner), text(c)),
            None => format!("{}?", text(inner)),
        },
        ExprKind::Unary { op, operand } => match op {
            UnOp::Neg => format!("-{}", text(operand)),
            UnOp::Not => format!("not {}", text(operand)),
        },
        ExprKind::Binary { op, lhs, rhs } => {
            let o = match op {
                BinOp::And => "and",
                BinOp::Or => "or",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::Range => "..",
                BinOp::RangeIncl => "..=",
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Rem => "%",
            };
            if matches!(op, BinOp::Range | BinOp::RangeIncl) {
                format!("{}{o}{}", text(lhs), text(rhs))
            } else {
                format!("{} {o} {}", text(lhs), text(rhs))
            }
        }
        ExprKind::Unit => "()".into(),
        ExprKind::Reweave(x) => format!("reweave {{ replace self with {} }}", text(x)),
        ExprKind::Replace(_) | ExprKind::Plug(_) => "reweave { … }".into(),
        ExprKind::Do(x) => format!("do {}", text(x)),
        ExprKind::Pay { call, .. } => format!("pay {} within …", text(call)),
        ExprKind::Fire { action, .. } => format!("fire {} compensate …", text(action)),
        ExprKind::WaitField { field, old, .. } => format!("wait {} != {}", text(field), text(old)),
        ExprKind::Together(_) | ExprKind::TogetherFor { .. } => "together { … }".into(),
        ExprKind::Weave { strand, key } => {
            let strand = strand.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(".");
            format!("weave {strand}{}", key.iter().map(|k| format!(" as {}", k.name)).collect::<String>())
        }
    }
}
