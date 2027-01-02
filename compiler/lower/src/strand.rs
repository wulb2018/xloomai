//! 函数的降级（按 [`Job`]）和线的单元：状态区、织入体与 `during` 的状态机、工具和接口的入口、线的头部。

use std::collections::{BTreeMap, BTreeSet, HashMap};

use x_sema::check::Signature;
use x_sema::ty::{Ty, TypeId};
use x_sema::resolve::DefKind;
use x_syntax::ast::{self, Block, FnOwner, ItemKind, MemberKind, StmtKind};
use x_xir::{FuncKind, Host, MType, StepSpec, StepUse, Value};

use crate::body::{Fl, Frame, Local, Own, RetMode, TryMode, Val, V};
use crate::build::{Bid, FB};
use crate::step::Stepping;
use crate::cx::{Cx, Job, StrandCx};
use crate::expr::abi_of;
use crate::layout::{up, Repr, Shape};

/// 把参数绑定成局部名字：机器值直接用，内存里的值用地址。返回用掉的参数个数。
fn bind_params(fl: &mut Fl, params: &[(String, Ty)], ps: &[Value]) -> usize {
    let mut i = 0;
    for (n, t) in params {
        let v = match fl.repr(t) {
            Repr::Zero => Val::Z,
            Repr::Scalar(_) => {
                i += 1;
                Val::S(ps[i - 1])
            }
            Repr::Mem => {
                i += 1;
                Val::M(ps[i - 1])
            }
        };
        fl.bind(n, Local::Val(v), t.clone(), false);
    }
    i
}

/// 从参数记录里取出参数，绑定成局部名字。
fn bind_record(fl: &mut Fl, params: &[(String, Ty)], rec: Value) -> Vec<V> {
    let (_, _, offs) = fl.arg_record(params);
    let mut out = Vec::new();
    for ((n, t), off) in params.iter().zip(offs) {
        let a = fl.b.padd(rec, off as i64);
        let v = fl.load_val(a, t);
        fl.bind(n, Local::Val(v), t.clone(), false);
        out.push(V::tmp(v));
    }
    out
}

/// 函数体走到结尾：没有返回值的函数正常返回，否则断线（类型检查保证走不到这里）。
fn finish_body(fl: &mut Fl, pos: ast::Pos) {
    if !fl.b.live() {
        return;
    }
    let rt = fl.ret_ty.clone();
    if matches!(fl.repr(&rt), Repr::Zero) || matches!(fl.ret, RetMode::Zero) {
        fl.emit_return(Val::Z, &rt, pos);
    } else {
        fl.fail_text("the function reached its end without a return value");
    }
}

fn add(fl: Fl) {
    let Fl { b, cx, .. } = fl;
    let f = b.finish();
    cx.add_func(f);
}

/// 源码里写的参数和返回类型：范围和长度限制从这里取。
#[derive(Clone, Copy, Default)]
struct Written<'t> {
    params: &'t [ast::Param],
    ret: Option<&'t ast::Type>,
}

impl<'t> Written<'t> {
    fn of(params: &'t [ast::Param], ret: &'t Option<ast::Type>) -> Self {
        Written { params, ret: ret.as_ref() }
    }
}

/// 函数开头检查参数上的限制，并记下返回类型上的（types.md 1.3）。
fn check_params(fl: &mut Fl, sig: &Signature, w: Written) {
    for p in w.params {
        fl.mark(p.ty.pos);
        let Some((_, t)) = sig.params.iter().find(|(n, _)| *n == p.name.name) else { continue };
        let Some(v) = fl.lookup(&p.name.name) else { continue };
        let v = fl.read_local(&v);
        let t = fl.sub(t);
        fl.check_written(v.v, &t, Some(&p.ty), &format!("parameter `{}`", p.name.name));
    }
    fl.ret_limit = w.ret.filter(|t| crate::limits::has_refine(t)).cloned();
}

/// 降级一个 `local` 函数：普通函数、方法、`act` 的 forward、线里的 `fn`、普通工具。
fn lower_local(cx: &mut Cx, name: &str, tool: bool, sig: &Signature, subst: HashMap<String, Ty>, recv: Option<&str>, w: Written, body: &Block) {
    let abi = abi_of(&mut cx.tys, sig);
    let (b, ps) = FB::new(name, FuncKind::Local, abi.params.clone(), abi.rets.clone());
    let mut i = 0;
    let out = if abi.out {
        i = 1;
        Some(ps[0])
    } else {
        None
    };
    let mut fl = Fl::new(cx, b, sig.ret.clone(), RetMode::Local { out }, Own::Call);
    fl.gives = fl.cx.giving;
    fl.subst = subst;
    if let (Some(rt), Some(rn)) = (&sig.recv, recv) {
        if sig.recv_mut {
            fl.bind(rn, Local::Recv { addr: ps[i], owner: ps[i + 1] }, rt.clone(), true);
            i += 2;
        } else {
            i += bind_params(&mut fl, &[(rn.to_string(), rt.clone())], &ps[i..]);
        }
    }
    bind_params(&mut fl, &sig.params, &ps[i..]);
    check_params(&mut fl, sig, w);
    if tool {
        fl.top = Some(fl.scopes.len() + 1);
    }
    fl.block(body);
    finish_body(&mut fl, body.pos);
    add(fl);
}

/// `act` 的 backward：参数是 forward 的参数加上 forward 的结果。
fn lower_backward(cx: &mut Cx, name: &str, sig: &Signature, subst: HashMap<String, Ty>, arg: Option<&ast::Ident>, body: &Block) {
    let mut params = Vec::new();
    for (_, t) in &sig.params {
        crate::expr::param_mtype(&mut cx.tys, t, &mut params);
    }
    crate::expr::param_mtype(&mut cx.tys, &sig.ret, &mut params);
    let (b, ps) = FB::new(name, FuncKind::Local, params, vec![]);
    let mut fl = Fl::new(cx, b, Ty::Unit, RetMode::Local { out: None }, Own::Call);
    fl.subst = subst;
    let i = bind_params(&mut fl, &sig.params, &ps);
    let rn = arg.map(|a| a.name.clone()).unwrap_or_else(|| "result".into());
    bind_params(&mut fl, &[(rn, sig.ret.clone())], &ps[i..]);
    fl.block(body);
    finish_body(&mut fl, body.pos);
    add(fl);
}

/// 入口要检查的一组参数限制：诊断里怎样称呼参数，以及每个参数的限制，按参数的顺序。
type Limits = (&'static str, Vec<Option<ast::Refine>>);

fn param_limits(ps: &[ast::Param]) -> Vec<Option<ast::Refine>> {
    ps.iter()
        .map(|p| match p.ty.terms.as_slice() {
            [one] => one.refine.clone(),
            _ => None,
        })
        .collect()
}

/// 成员的入口要检查的限制：工具写的（agent.md 第 3 节），别的线调用的成员自己写的，以及它实现的接口的成员写的（types.md 1.3、remote.md 第 3 节）。
fn limits(cx: &mut Cx, m: &MemberKind) -> Vec<Limits> {
    let mut out = Vec::new();
    let name = match m {
        MemberKind::Tool(t) => {
            out.push(("tool parameter", param_limits(&t.params)));
            &t.name.name
        }
        MemberKind::Fn(fd) => {
            out.push(("parameter", param_limits(&fd.sig.params)));
            &fd.sig.name.name
        }
        MemberKind::Act(a) => {
            out.push(("parameter", param_limits(&a.sig.params)));
            &a.sig.name.name
        }
        _ => return out,
    };
    for i in given(cx) {
        for im in &i.members {
            let (n, params) = match &im.sig {
                ast::Sig::Fn(s) => (&s.name.name, &s.params),
                ast::Sig::Act(s) => (&s.name.name, &s.params),
            };
            if n == name {
                out.push(("parameter", param_limits(params)));
            }
        }
    }
    out
}

/// 这根线 `give` 的接口，每个只出现一次。
fn given<'w>(cx: &mut Cx<'_, '_, 'w>) -> Vec<&'w ast::Interface> {
    let mut out = Vec::new();
    let mut gives: Vec<(String, TypeId)> = match &cx.st {
        Some(st) => st.gives.iter().filter_map(|(k, t)| if let Ty::Iface(id) = t { Some((k.clone(), id.clone())) } else { None }).collect(),
        None => Vec::new(),
    };
    gives.sort_by(|a, b| a.0.cmp(&b.0));
    let mut seen: Vec<TypeId> = Vec::new();
    for (_, id) in gives {
        if seen.contains(&id) {
            continue;
        }
        let Some(d) = cx.tys.q.def(id.m, &id.name) else { continue };
        seen.push(id);
        if let ItemKind::Interface(i) = cx.tys.q.item(&d) {
            out.push(i);
        }
    }
    out
}

fn check_all(fl: &mut Fl, params: &[(String, Ty)], lims: &[Limits], args: Value) {
    for (who, ls) in lims {
        check_limits(fl, params, ls, args, who);
    }
}

/// 在执行函数体之前检查参数的限制（agent.md 第 3 节）：不满足时用 `host.report` 写明原因，然后 `cancel`。
/// `args` 是参数记录。
fn check_limits(fl: &mut Fl, params: &[(String, Ty)], lims: &[Option<ast::Refine>], args: Value, who: &str) {
    use x_xir::{Op, Term};
    if lims.iter().all(|l| l.is_none()) {
        return;
    }
    let (_, _, offs) = fl.arg_record(params);
    for (k, ((pname, t), off)) in params.iter().zip(offs).enumerate() {
        let Some(Some(r)) = lims.get(k) else { continue };
        let a = fl.b.padd(args, off as i64);
        let v = fl.load_val(a, t);
        let Some(ok) = fl.range_ok(v, t, r) else { continue };
        let bad = fl.b.blk("limit_bad");
        let good = fl.b.blk("limit_ok");
        fl.b.brif(ok, good, &[], bad, &[]);
        fl.b.switch_to(bad);
        let subject = if r.kind == ast::RefineKind::Len { format!("the length of {who} `{pname}`") } else { format!("{who} `{pname}`") };
        let range = crate::tools::range_text(r);
        let (p, n) = fl.text(&format!("{subject} must be in {range}"));
        fl.b.op0(Op::Host(Host::Report { text: p, len: n }));
        fl.b.term_dead(Term::Cancel);
        fl.b.switch_to(good);
    }
}

/// 宿主调用的入口：从参数记录取出参数，调用 `local` 函数，结果写进返回槽。
fn lower_entry(cx: &mut Cx, name: &str, sig: &Signature, target: &str, bwd: bool, lims: &[Limits]) {
    cx.entries.insert(name.to_string());
    let (b, ps) = FB::new(name, FuncKind::Entry, vec![MType::Ptr, MType::Ptr, MType::Ptr], vec![MType::I32]);
    let (args, ret) = (ps[1], ps[2]);
    let mut fl = Fl::new(cx, b, sig.ret.clone(), RetMode::Slot { ptr: ret }, Own::Call);
    check_all(&mut fl, &sig.params, lims, args);
    let (_, _, offs) = fl.arg_record(&sig.params);
    let mut vals = Vec::new();
    for ((_, t), off) in sig.params.iter().zip(offs) {
        let a = fl.b.padd(args, off as i64);
        match fl.repr(t) {
            Repr::Zero => {}
            Repr::Scalar(m) => vals.push(fl.b.load(m, a, 0)),
            Repr::Mem => vals.push(a),
        }
    }
    if bwd {
        match fl.repr(&sig.ret) {
            Repr::Zero => {}
            Repr::Scalar(m) => vals.push(fl.b.load(m, ret, 0)),
            Repr::Mem => vals.push(ret),
        }
        fl.b.call(target, &vals, &[]);
    } else {
        let abi = fl.abi(sig);
        if abi.out {
            vals.insert(0, ret);
        }
        let rs = fl.b.call(target, &vals, &abi.rets);
        if let Some(&r) = rs.first() {
            fl.b.store(r, ret, 0);
        }
        own_result(&mut fl, ret, &sig.ret);
    }
    let z = fl.b.i32(0);
    fl.b.ret(&[z]);
    add(fl);
}

/// 交给宿主的结果不能指着线的内存：入口返回以后，那里的旧值随时会放掉（backward 还要用这个结果）。
fn own_result(fl: &mut Fl, ret: Value, t: &Ty) {
    if fl.cx.v2 && fl.cx.tys.has_heap(t) {
        let v = fl.load_val(ret, t);
        let o = fl.owner();
        let v = fl.keep_val(o, v, t);
        fl.store_val(ret, v, t);
    }
}

/// v0.2 的状态机收尾：写好入口块的分派，安排跨越等待的值（step.rs），记下帧，加进单元。
fn finish_step(mut fl: Fl, entry: Bid, start: Bid, k: Value, header: u64, align: u64, purpose: StepUse) -> x_xir::Frame {
    let st = fl.stepping.take().expect("a state machine");
    let cases: Vec<(i128, Bid)> = st.resumes.iter().enumerate().map(|(i, b)| (i as i128 + 1, *b)).collect();
    fl.b.set_entry_switch(entry, k, start, &cases);
    let frame = fl.b.stepify(st.frame, header, align, &st.resumes);
    fl.b.kind = FuncKind::StepWith(StepSpec { purpose, frame: Some(frame) });
    add(fl);
    frame
}

/// 新建一个状态机：入口块读出恢复点，由 `head` 从帧的开头取出别的值（入口块每次执行都会经过，这些值随时可用），
/// 然后切到起点。返回入口块、起点、恢复点的值和 `head` 的结果。
fn begin_step<'x, 'a, 'c, 'w, T>(
    cx: &'x mut Cx<'a, 'c, 'w>,
    name: &str,
    purpose: StepUse,
    ret_ty: Ty,
    ret: RetMode,
    own: Own,
    head: impl FnOnce(&mut FB, Value) -> T,
) -> (Fl<'x, 'a, 'c, 'w>, Bid, Bid, Value, T) {
    let (mut b, ps) = FB::new(name, FuncKind::StepWith(StepSpec { purpose, frame: None }), vec![MType::Ptr], vec![MType::I32]);
    let fp = ps[0];
    let k = b.load(MType::I32, fp, 0);
    let got = head(&mut b, fp);
    let entry = b.entry();
    let start = b.blk("start");
    b.pin(start);
    b.switch_to(start);
    let mut fl = Fl::new(cx, b, ret_ty, ret, own);
    fl.stepping = Some(Stepping { frame: fp, resumes: Vec::new() });
    (fl, entry, start, k, got)
}

/// v0.2：会等待的函数编译成 `step local` 状态机（xir.md 13.1），参数、结果的位置见 `step::local_layout`。
fn lower_local_step(cx: &mut Cx, name: &str, sig: &Signature, subst: HashMap<String, Ty>, recv: Option<&str>, w: Written, body: &Block) {
    let abi = abi_of(&mut cx.tys, sig);
    let (poffs, roffs, header) = crate::step::local_layout(&abi.params, &abi.rets);
    let ret = abi.rets.first().map(|t| (roffs[0], *t));
    let params = abi.params.clone();
    let (mut fl, entry, start, k, ps) = begin_step(cx, name, StepUse::Local, sig.ret.clone(), RetMode::Zero, Own::Call, |b, fp| {
        params.iter().zip(&poffs).map(|(t, off)| b.load(*t, fp, *off as i64)).collect::<Vec<Value>>()
    });
    let mut i = 0;
    let out = if abi.out {
        i = 1;
        Some(ps[0])
    } else {
        None
    };
    fl.ret = RetMode::StepLocal { out, ret };
    fl.gives = fl.cx.giving;
    fl.subst = subst;
    if let (Some(rt), Some(rn)) = (&sig.recv, recv) {
        if sig.recv_mut {
            fl.bind(rn, Local::Recv { addr: ps[i], owner: ps[i + 1] }, rt.clone(), true);
            i += 2;
        } else {
            i += bind_params(&mut fl, &[(rn.to_string(), rt.clone())], &ps[i..]);
        }
    }
    bind_params(&mut fl, &sig.params, &ps[i..]);
    check_params(&mut fl, sig, w);
    fl.top = Some(fl.scopes.len() + 1);
    fl.block(body);
    finish_body(&mut fl, body.pos);
    finish_step(fl, entry, start, k, header, 4, StepUse::Local);
}

/// v0.2：会等待的 backward 编译成 `step local`（xir.md 13.6）。参数是 forward 的参数加上 forward 的结果，没有结果。
fn lower_backward_step(cx: &mut Cx, name: &str, sig: &Signature, subst: HashMap<String, Ty>, arg: Option<&ast::Ident>, body: &Block) {
    let params = backward_params(cx, sig);
    let (poffs, _, header) = crate::step::local_layout(&params, &[]);
    let (mut fl, entry, start, k, ps) = begin_step(cx, name, StepUse::Local, Ty::Unit, RetMode::StepLocal { out: None, ret: None }, Own::Call, |b, fp| {
        params.iter().zip(&poffs).map(|(t, off)| b.load(*t, fp, *off as i64)).collect::<Vec<Value>>()
    });
    fl.subst = subst;
    let i = bind_params(&mut fl, &sig.params, &ps);
    let rn = arg.map(|a| a.name.clone()).unwrap_or_else(|| "result".into());
    bind_params(&mut fl, &[(rn, sig.ret.clone())], &ps[i..]);
    fl.block(body);
    finish_body(&mut fl, body.pos);
    finish_step(fl, entry, start, k, header, 4, StepUse::Local);
}

/// backward 的参数（XIR 的类型）：forward 的参数加上 forward 的结果。
fn backward_params(cx: &mut Cx, sig: &Signature) -> Vec<MType> {
    let mut params = Vec::new();
    for (_, t) in &sig.params {
        crate::expr::param_mtype(&mut cx.tys, t, &mut params);
    }
    crate::expr::param_mtype(&mut cx.tys, &sig.ret, &mut params);
    params
}

/// v0.2：宿主调用会等待的成员的入口编译成 `step call`（xir.md 13.1）：帧的开头是恢复点、`this`、`args`、`ret`。
/// 从参数记录取出参数，调用成员的 `step local` 版本，结果写进返回槽。`bwd`：backward 的入口，
/// 返回槽里放的是 forward 的结果，它是 backward 的最后一个参数。
fn lower_entry_step(cx: &mut Cx, name: &str, sig: &Signature, target: &str, bwd: bool, lims: &[Limits]) {
    cx.entries.insert(name.to_string());
    let bparams = backward_params(cx, sig);
    let (mut fl, entry, start, k, (args, ret)) =
        begin_step(cx, name, StepUse::Call, sig.ret.clone(), RetMode::Zero, Own::Call, |b, fp| (b.load(MType::Ptr, fp, 16), b.load(MType::Ptr, fp, 24)));
    check_all(&mut fl, &sig.params, lims, args);
    let (_, _, offs) = fl.arg_record(&sig.params);
    let mut vals = Vec::new();
    for ((_, t), off) in sig.params.iter().zip(offs) {
        let a = fl.b.padd(args, off as i64);
        match fl.repr(t) {
            Repr::Zero => {}
            Repr::Scalar(m) => vals.push(fl.b.load(m, a, 0)),
            Repr::Mem => vals.push(a),
        }
    }
    if bwd {
        match fl.repr(&sig.ret) {
            Repr::Zero => {}
            Repr::Scalar(m) => vals.push(fl.b.load(m, ret, 0)),
            Repr::Mem => vals.push(ret),
        }
        let abi = crate::expr::Abi { params: bparams, rets: Vec::new(), out: false };
        fl.call_step(target, &vals, &abi);
    } else {
        let abi = fl.abi(sig);
        if abi.out {
            vals.insert(0, ret);
        }
        let rs = fl.call_step(target, &vals, &abi);
        if let Some(&r) = rs.first() {
            fl.b.store(r, ret, 0);
        }
        own_result(&mut fl, ret, &sig.ret);
    }
    fl.step_done();
    finish_step(fl, entry, start, k, 32, 8, StepUse::Call);
}

/// 测试（xir.md 14.1）：`step call` 函数，`this`、`args`、`ret` 都是空指针，做完返回 0。
pub(crate) fn lower_test(cx: &mut Cx, name: &str, body: &Block) {
    let (mut fl, entry, start, k, ()) = begin_step(cx, name, StepUse::Call, Ty::Unit, RetMode::Zero, Own::Call, |_, _| ());
    // 测试里的 `?` 遇到错误时，测试失败，说出是什么错误（types.md 6.1）。
    fl.try_ = TryMode::Report;
    fl.block(body);
    finish_body(&mut fl, body.pos);
    finish_step(fl, entry, start, k, 32, 8, StepUse::Call);
}

/// 返回 `Preview[T]` 的工具：草稿或提交。
/// `step`：v0.2 里工具会等待时，草稿、提交编译成 `step call`（xir.md 13.1），`args`、`ret` 从帧的开头取。
#[allow(clippy::too_many_arguments)]
fn lower_preview(cx: &mut Cx, name: &str, sig: &Signature, written: Option<&ast::Type>, body: &Block, apply: bool, step: bool, lims: &[Limits]) {
    let t = match &sig.ret {
        Ty::Preview(x) => (**x).clone(),
        other => other.clone(),
    };
    let rt = if apply { Ty::Unit } else { t.clone() };
    let (mut fl, args, ret, head) = if step {
        let (fl, entry, start, k, (args, ret)) =
            begin_step(cx, name, StepUse::Call, rt, RetMode::Zero, Own::Call, |b, fp| (b.load(MType::Ptr, fp, 16), b.load(MType::Ptr, fp, 24)));
        (fl, args, ret, Some((entry, start, k)))
    } else {
        let (b, ps) = FB::new(name, FuncKind::Entry, vec![MType::Ptr, MType::Ptr, MType::Ptr], vec![MType::I32]);
        let (args, ret) = (ps[1], ps[2]);
        (Fl::new(cx, b, rt, RetMode::Zero, Own::Call), args, ret, None)
    };
    fl.ret = RetMode::Slot { ptr: ret };
    fl.try_ = TryMode::Report;
    if !apply {
        fl.ret_limit = crate::tools::arg_of(written, "Preview", 0).filter(|t| crate::limits::has_refine(t)).cloned();
        check_all(&mut fl, &sig.params, lims, args);
    }
    bind_record(&mut fl, &sig.params, args);
    for s in &body.stmts {
        match &s.kind {
            StmtKind::Draft(d) => {
                if !apply {
                    fl.block(d);
                }
            }
            StmtKind::Apply { binding, body } => {
                if apply {
                    fl.push();
                    let v = fl.load_val(ret, &t);
                    fl.bind(&binding.name, Local::Val(v), t.clone(), false);
                    fl.block(body);
                    fl.pop();
                }
            }
            _ => fl.stmt(s),
        }
    }
    if fl.b.live() {
        if apply {
            let z = fl.b.i32(0);
            fl.b.ret(&[z]);
        } else {
            fl.fail_text("the draft reached its end without a return value");
        }
    }
    match head {
        Some((entry, start, k)) => {
            finish_step(fl, entry, start, k, 32, 8, StepUse::Call);
        }
        None => add(fl),
    }
}

/// 状态机：织入体或 `during` 体。返回帧的大小和对齐。
/// 织入体（`path` 为空）或 `during` 体的状态机。
fn lower_step(cx: &mut Cx, name: &str, body: &Block, init: &[(String, &ast::Expr, Ty)], path: &[String]) -> x_xir::Frame {
    let st = cx.st.as_mut().expect("in a strand");
    st.cur_during = path.to_vec();
    let mine = st.inner_durings.get(path).cloned();
    // 直接写在体里的 `during`：每次执行开始时清掉它们的标记（spec/xir.md 12.4）。
    let mut flags = Vec::new();
    for s in &body.stmts {
        if let StmtKind::During(d) = &s.kind {
            let mut p = path.to_vec();
            p.push(d.dep.name.clone());
            let flag = st.hidden(4, 4);
            st.inner_durings.insert(p, crate::cx::InnerDuring { flag, caps: Vec::new() });
            flags.push(flag);
        }
    }
    let v2 = cx.v2;
    let (mut fl, entry, start, k) = if v2 {
        // v0.2：临时值放在这次执行的临时主人名下（它活到这次执行结束，xir.md 7.1），局部名字由 step.rs 安排。
        let (fl, entry, start, k, ()) = begin_step(cx, name, StepUse::Scope, Ty::Unit, RetMode::Zero, Own::Call, |_, _| ());
        (fl, entry, start, k)
    } else {
        let (b, ps) = FB::new(name, FuncKind::Step, vec![MType::Ptr], vec![MType::I32]);
        let fp = ps[0];
        let mut fl = Fl::new(cx, b, Ty::Unit, RetMode::Zero, Own::Strand);
        fl.frame = Some(Frame { ptr: fp, size: 4, align: 4, resumes: Vec::new() });
        let entry = fl.b.entry();
        let k = fl.b.load(MType::I32, fp, 0);
        let start = fl.b.blk("start");
        fl.b.pin(start);
        fl.b.switch_to(start);
        (fl, entry, start, k)
    };
    if let Some(inner) = mine {
        // 外层这一次没有执行到这个 `during` 语句：什么也不做。
        let s = fl.b.host1(Host::State);
        let f = fl.b.load(MType::I32, s, inner.flag as i64);
        let zero = fl.b.i32(0);
        let off = fl.b.icmp(x_xir::IntCC::Eq, f, zero);
        let skip = fl.b.blk("not_reached");
        let go = fl.b.blk("reached");
        fl.b.brif(off, skip, &[], go, &[]);
        fl.b.switch_to(skip);
        fl.emit_return(Val::Z, &Ty::Unit, body.pos);
        fl.b.switch_to(go);
        // 外层的局部名字：外层执行到 `during` 语句时存进了状态区。
        for (n, t, off) in &inner.caps {
            let s = fl.b.host1(Host::State);
            let a = fl.b.padd(s, *off as i64);
            let v = fl.load_val(a, t);
            fl.bind_const(n, t, V::tmp(v));
        }
    }
    if !flags.is_empty() {
        let s = fl.b.host1(Host::State);
        let zero = fl.b.i32(0);
        for f in flags {
            fl.b.store(zero, s, f as i64);
        }
    }
    // 线的字段：织入开始时求初始值。v0.2 的 keep 已经有值（换线时交接过来，或者上一次激活留下的）就不再求（xir.md 6.3）。
    for (n, e, t) in init {
        let flag = fl.cx.st.as_ref().and_then(|st| st.keep_flags.get(n).copied());
        let kept = flag.map(|fo| {
            let s = fl.b.host1(Host::State);
            let f = fl.b.load(MType::I8, s, fo as i64);
            let zero = fl.b.i8(0);
            let has = fl.b.icmp(x_xir::IntCC::Ne, f, zero);
            let skip = fl.b.blk("keep_kept");
            let go = fl.b.blk("keep_init");
            fl.b.brif(has, skip, &[], go, &[]);
            fl.b.switch_to(go);
            (skip, fo)
        });
        let was = fl.mark(e.pos);
        let v = fl.expr_to(e, t);
        let written = fl.written_state(n);
        fl.check_written(v.v, t, written.as_ref(), &format!("`{n}`"));
        fl.b.at = was;
        if let Some(st) = &fl.cx.st {
            if let Some((off, _)) = st.fields.get(n).cloned() {
                let s = fl.b.host1(Host::State);
                let a = fl.b.padd(s, off as i64);
                let p = crate::body::PlaceV { addr: a, own: Own::Strand };
                fl.part_set(&p, v, t);
            }
        }
        if let Some((skip, fo)) = kept {
            let s = fl.b.host1(Host::State);
            let one = fl.b.i8(1);
            fl.b.store(one, s, fo as i64);
            fl.b.jump(skip, &[]);
            fl.b.switch_to(skip);
        }
    }
    fl.top = Some(fl.scopes.len() + 1);
    fl.block(body);
    finish_body(&mut fl, body.pos);
    if v2 {
        return finish_step(fl, entry, start, k, 4, 4, StepUse::Scope);
    }
    let fr = fl.frame.take().expect("a state machine has a frame");
    let cases: Vec<(i128, crate::build::Bid)> = fr.resumes.iter().enumerate().map(|(i, b)| (i as i128 + 1, *b)).collect();
    fl.b.set_entry_switch(entry, k, start, &cases);
    add(fl);
    x_xir::Frame { size: up(fr.size, fr.align).max(4), align: fr.align.max(4) }
}

/// 处理队列里的一个函数。
pub fn lower_job<'w>(cx: &mut Cx<'_, '_, 'w>, name: &str, job: &Job) {
    let (sig, subst) = cx.job_sig(job);
    cx.giving = cx.gives_new(job);
    match job {
        Job::Item { file, item, .. } | Job::ItemBwd { file, item, .. } | Job::ItemStep { file, item, .. } | Job::ItemBwdStep { file, item, .. } => {
            cx.file = *file;
            let w = cx.w;
            let Some(ast) = &w.files[*file].ast else { return };
            match (&ast.items[*item].kind, job) {
                (ItemKind::Fn(fd), _) => {
                    let recv = match &fd.owner {
                        Some(FnOwner::Receiver { name, .. }) => Some(name.name.as_str()),
                        _ => None,
                    };
                    if matches!(job, Job::ItemStep { .. }) {
                        lower_local_step(cx, name, &sig, subst, recv, Written::of(&fd.sig.params, &fd.sig.ret), &fd.body);
                    } else {
                        lower_local(cx, name, false, &sig, subst, recv, Written::of(&fd.sig.params, &fd.sig.ret), &fd.body);
                    }
                }
                (ItemKind::Act(a), Job::ItemStep { .. }) => lower_local_step(cx, name, &sig, subst, None, Written::of(&a.sig.params, &a.sig.ret), &a.forward),
                (ItemKind::Act(a), Job::ItemBwdStep { .. }) => lower_backward_step(cx, name, &sig, subst, a.backward_arg.as_ref(), &a.backward),
                (ItemKind::Act(a), Job::Item { .. }) => lower_local(cx, name, false, &sig, subst, None, Written::of(&a.sig.params, &a.sig.ret), &a.forward),
                (ItemKind::Act(a), _) => lower_backward(cx, name, &sig, subst, a.backward_arg.as_ref(), &a.backward),
                _ => {}
            }
        }
        Job::Member { idx }
        | Job::MemberBwd { idx }
        | Job::Entry { idx }
        | Job::EntryBwd { idx }
        | Job::Draft { idx }
        | Job::Apply { idx }
        | Job::MemberStep { idx }
        | Job::MemberBwdStep { idx } => {
            let (file, ast) = {
                let st = cx.st.as_ref().expect("a member of a strand");
                (st.file, st.ast)
            };
            cx.file = file;
            let m = &ast.members[*idx].kind;
            let lims = limits(cx, m);
            match (m, job) {
                (MemberKind::Fn(fd), Job::Member { .. }) => {
                    let w = Written::of(&fd.sig.params, &fd.sig.ret);
                    lower_local(cx, name, false, &sig, subst, None, w, &fd.body);
                }
                (MemberKind::Tool(t), Job::Member { .. }) => lower_local(cx, name, true, &sig, subst, None, Written::of(&t.params, &t.ret), &t.body),
                (MemberKind::Act(a), Job::Member { .. }) => lower_local(cx, name, false, &sig, subst, None, Written::of(&a.sig.params, &a.sig.ret), &a.forward),
                (MemberKind::Act(a), Job::MemberBwd { .. }) => lower_backward(cx, name, &sig, subst, a.backward_arg.as_ref(), &a.backward),
                (MemberKind::Fn(fd), Job::MemberStep { .. }) => {
                    let w = Written::of(&fd.sig.params, &fd.sig.ret);
                    lower_local_step(cx, name, &sig, subst, None, w, &fd.body);
                }
                (MemberKind::Tool(t), Job::MemberStep { .. }) => lower_local_step(cx, name, &sig, subst, None, Written::of(&t.params, &t.ret), &t.body),
                (MemberKind::Act(a), Job::MemberStep { .. }) => lower_local_step(cx, name, &sig, subst, None, Written::of(&a.sig.params, &a.sig.ret), &a.forward),
                (MemberKind::Act(a), Job::MemberBwdStep { .. }) => lower_backward_step(cx, name, &sig, subst, a.backward_arg.as_ref(), &a.backward),
                (_, Job::Entry { idx }) if cx.may_wait(&Job::Member { idx: *idx }) => {
                    let target = cx.want(Job::MemberStep { idx: *idx });
                    lower_entry_step(cx, name, &sig, &target, false, &lims);
                }
                (_, Job::EntryBwd { idx }) if cx.may_wait(&Job::MemberBwd { idx: *idx }) => {
                    let target = cx.want(Job::MemberBwdStep { idx: *idx });
                    lower_entry_step(cx, name, &sig, &target, true, &[]);
                }
                (_, Job::Entry { idx }) => {
                    let target = cx.want(Job::Member { idx: *idx });
                    lower_entry(cx, name, &sig, &target, false, &lims);
                }
                (_, Job::EntryBwd { idx }) => {
                    let target = cx.want(Job::MemberBwd { idx: *idx });
                    lower_entry(cx, name, &sig, &target, true, &[]);
                }
                (MemberKind::Tool(t), Job::Draft { idx }) => {
                    let step = cx.may_wait(&Job::Member { idx: *idx });
                    lower_preview(cx, name, &sig, t.ret.as_ref(), &t.body, false, step, &lims);
                }
                (MemberKind::Tool(t), Job::Apply { idx }) => {
                    let step = cx.may_wait(&Job::Member { idx: *idx });
                    lower_preview(cx, name, &sig, t.ret.as_ref(), &t.body, true, step, &[]);
                }
                _ => {}
            }
        }
        Job::Migrate { idx } => {
            let ast = cx.st.as_ref().expect("a member of a strand").ast;
            if let MemberKind::Migrate(mg) = &ast.members[*idx].kind {
                lower_local(cx, name, false, &sig, subst, None, Written::default(), &mg.body);
            }
        }
    }
}

/// 依次降级队列里的函数（降级时还会往队列里加）。
pub fn drain(cx: &mut Cx) {
    while let Some((name, job)) = cx.queue.pop_front() {
        lower_job(cx, &name, &job);
    }
}

// ---------------------------------------------------------------- 线

fn collect_durings<'w>(b: &'w Block, path: &[String], out: &mut Vec<(Vec<String>, &'w Block)>) {
    for s in &b.stmts {
        if let StmtKind::During(d) = &s.kind {
            let mut p = path.to_vec();
            p.push(d.dep.name.clone());
            out.push((p.clone(), &d.body));
            collect_durings(&d.body, &p, out);
        }
    }
}

/// 降级一根线：生成它的单元的全部内容。
pub fn lower_strand<'w>(cx: &mut Cx<'_, '_, 'w>, file: usize, s: &'w ast::Strand) {
    cx.file = file;
    let m = cx.w.files[file].module;
    let id = TypeId { m, name: s.name.name.clone() };
    let full = cx.tys.full(&id);
    // 状态区：字段按声明的顺序排。
    let mut field_list: Vec<(String, Ty, &ast::Expr)> = Vec::new();
    let mut consts = HashMap::new();
    let mut needs = HashMap::new();
    let mut gives = HashMap::new();
    let mut callables = HashMap::new();
    let mut need_decls = Vec::new();
    // 写了 `many` 的键（types.md 9.6）。
    let mut many = std::collections::HashSet::new();
    let mut give_decls = Vec::new();
    for (i, mem) in s.members.iter().enumerate() {
        let one_of_many = matches!(&mem.kind, MemberKind::Need(ast::Need { many: true, .. }) | MemberKind::Give(ast::Give { many: true, .. }));
        if one_of_many && !cx.v2 {
            cx.diag("X1101", mem.pos, "not supported yet: `many` needs xir 0.2");
        }
        match &mem.kind {
            MemberKind::Var(v) => field_list.push((v.name.name.clone(), cx.tys.q.conv(file, &v.ty, &[]), &v.init)),
            MemberKind::Keep(k) => field_list.push((k.name.name.clone(), cx.tys.q.conv(file, &k.ty, &[]), &k.init)),
            MemberKind::Const(c) => {
                consts.insert(c.name.name.clone(), c);
            }
            MemberKind::Need(n) => {
                let t = cx.tys.q.iface_ref(file, &n.iface);
                needs.insert(n.key.name.clone(), t.clone());
                if n.many && cx.v2 {
                    many.insert(n.key.name.as_str());
                }
                need_decls.push((n.key.name.clone(), t, n.iface.major, n.optional, mem.pos));
            }
            MemberKind::Give(g) => {
                let t = cx.tys.q.iface_ref(file, &g.iface);
                gives.insert(g.key.name.clone(), t.clone());
                if g.many && cx.v2 {
                    many.insert(g.key.name.as_str());
                }
                give_decls.push((g.key.name.clone(), t, g.iface.major, mem.pos));
            }
            MemberKind::Fn(fd) => {
                callables.insert(fd.sig.name.name.clone(), i);
            }
            MemberKind::Act(a) => {
                callables.insert(a.sig.name.name.clone(), i);
            }
            MemberKind::Tool(t) => {
                callables.insert(t.name.name.clone(), i);
            }
            MemberKind::Weave(_) | MemberKind::During(_) | MemberKind::Migrate(_) => {}
        }
    }
    let lays: Vec<_> = field_list.iter().map(|(_, t, _)| cx.tys.info(t).lay).collect();
    let (offs, state) = x_xir::xtype::record(&lays);
    let fields: HashMap<String, (u64, Ty)> = field_list.iter().zip(&offs).map(|((n, t, _), o)| (n.clone(), (*o, t.clone()))).collect();
    let item = cx.w.files[file].ast.as_ref().and_then(|a| a.items.iter().position(|it| matches!(&it.kind, ItemKind::Strand(x) if std::ptr::eq(x, s)))).unwrap_or(0);
    cx.st = Some(StrandCx {
        file,
        item,
        ast: s,
        id: id.clone(),
        full: crate::layout::sym(&full),
        fields,
        keep_flags: HashMap::new(),
        consts,
        needs,
        gives,
        callables,
        acts: BTreeSet::new(),
        writes: BTreeSet::new(),
        state_end: state.size,
        state_align: state.align.max(1),
        cur_during: Vec::new(),
        inner_durings: HashMap::new(),
    });

    // v0.2：每个 keep 一个字节的标志（xir.md 6.3）。
    if cx.v2 {
        let st = cx.st.as_mut().expect("set just now");
        for mem in &s.members {
            if let MemberKind::Keep(k) = &mem.kind {
                let f = st.hidden(1, 1);
                st.keep_flags.insert(k.name.name.clone(), f);
            }
        }
    }

    // 织入体。
    let weave_name = format!("{}.weave", crate::layout::sym(&full));
    let empty = Block { stmts: Vec::new(), pos: s.name.pos };
    let weave_body = s.members.iter().find_map(|m| if let MemberKind::Weave(b) = &m.kind { Some(b) } else { None }).unwrap_or(&empty);
    let init: Vec<(String, &ast::Expr, Ty)> = field_list.iter().map(|(n, t, e)| (n.clone(), *e, t.clone())).collect();
    let weave_frame = lower_step(cx, &weave_name, weave_body, &init, &[]);

    // during：线的成员，以及直接写在织入体、`during` 体里的（外层在前）。
    let mut durings_src = Vec::new();
    for m in &s.members {
        match &m.kind {
            MemberKind::During(d) => {
                let p = vec![d.dep.name.clone()];
                durings_src.push((p.clone(), &d.body));
                collect_durings(&d.body, &p, &mut durings_src);
            }
            MemberKind::Weave(b) => collect_durings(b, &[], &mut durings_src),
            _ => {}
        }
    }
    let mut durings = Vec::new();
    for (path, body) in durings_src {
        let fname = format!("{}.during.{}", crate::layout::sym(&full), path.join("."));
        let frame = lower_step(cx, &fname, body, &[], &path);
        durings.push(x_xir::During { path, func: fname, frame, pos: x_xir::Pos::default() });
    }

    // 工具。
    let mut tools = Vec::new();
    let mut tool_types = Vec::new();
    for (i, m) in s.members.iter().enumerate() {
        match &m.kind {
            MemberKind::Tool(t) => {
                let sig = cx.tys.q.member_sig(file, &m.kind);
                let params = sig.params.iter().map(|(n, t)| (n.clone(), cx.tys.canon(t))).collect();
                tool_types.extend(sig.params.iter().map(|(_, t)| t.clone()));
                tool_types.push(sig.ret.clone());
                let imp = if matches!(sig.ret, Ty::Preview(_)) {
                    x_xir::ToolImpl::Preview { draft: cx.want(Job::Draft { idx: i }), apply: cx.want(Job::Apply { idx: i }) }
                } else {
                    x_xir::ToolImpl::Entry(cx.want(Job::Entry { idx: i }))
                };
                tools.push(x_xir::Tool { name: t.name.name.clone(), params, ret: cx.tys.canon(&sig.ret), imp, pos: x_xir::Pos::default() });
            }
            MemberKind::Migrate(_) => {
                // 换线时的交接（xir.md 6.3）在下面和 keep 一起生成；v0.1 的镜像里没有。
            }
            // 没有被用到的成员也降级：早点发现不支持的写法。
            MemberKind::Fn(_) | MemberKind::Act(_) if cx.tys.q.member_sig(file, &m.kind).generics.is_empty() => {
                cx.want(Job::Member { idx: i });
                if matches!(m.kind, MemberKind::Act(_)) {
                    cx.want(Job::MemberBwd { idx: i });
                }
            }
            _ => {}
        }
    }
    let (keeps, migrates, keep_types) = if cx.v2 { keep_tables(cx, s) } else { (Vec::new(), Vec::new(), Vec::new()) };
    drain(cx);

    // 接口、膜、类型表。
    let mut sig_types: Vec<Ty> = tool_types;
    sig_types.extend(keep_types);
    // 字段表（xir.md 6.3a）：测试宿主用它读出字段，比较 `act` 撤销以后的值。
    let mut table = Vec::new();
    if cx.tests && s.members.iter().any(|m| matches!(m.kind, MemberKind::Act(_))) {
        for ((n, t, _), at) in field_list.iter().zip(&offs) {
            table.push(x_xir::StateField { name: n.clone(), ty: cx.tys.canon(t), at: *at, pos: x_xir::Pos::default() });
            sig_types.push(t.clone());
        }
    }
    let mut needs_out = Vec::new();
    let mut ifaces: BTreeMap<String, x_xir::Iface> = BTreeMap::new();
    let mut membranes: BTreeMap<String, x_xir::Membrane> = BTreeMap::new();
    for (key, t, major, optional, _pos) in &need_decls {
        match t {
            Ty::Iface(iid) => {
                let name = cx.tys.full(iid);
                iface_decl(cx, iid, *major, &mut ifaces, &mut sig_types);
                needs_out.push(x_xir::Need { key: key.clone(), target: name, major: *major as u32, membrane: false, optional: *optional, many: many.contains(key.as_str()), pos: x_xir::Pos::default() });
            }
            Ty::Membrane(mid) => {
                let name = cx.tys.full(mid);
                membrane_decl(cx, mid, *major, &mut membranes, &mut sig_types);
                needs_out.push(x_xir::Need { key: key.clone(), target: name, major: *major as u32, membrane: true, optional: *optional, many: false, pos: x_xir::Pos::default() });
            }
            _ => {}
        }
    }
    let mut gives_out = Vec::new();
    for (key, t, major, _pos) in &give_decls {
        if let Ty::Iface(iid) = t {
            iface_decl(cx, iid, *major, &mut ifaces, &mut sig_types);
            gives_out.push(x_xir::Give { key: key.clone(), iface: cx.tys.full(iid), major: *major as u32, many: many.contains(key.as_str()), pos: x_xir::Pos::default() });
        }
    }
    let types = type_table(cx, &sig_types);
    // 网络范围和监听（net.md 第 3、4、9 节，xir.md 6.4）：所有网络依赖携带范围，只有原有 HTTP 客户端携带 key；
    // 根包 `listen` 到这根线的地址。只有 xir 0.2 有这三种行。
    let (mut nets, mut keys, mut listens) = (Vec::new(), Vec::new(), Vec::new());
    let pkg = cx.w.modules[cx.w.files[file].module].pkg;
    if let (true, Some(p)) = (cx.v2 && !cx.w.files[file].test, pkg) {
        let network = need_decls.iter().any(|(_, t, ..)| matches!(t, Ty::Iface(iid) if x_sema::netperm::requires_scope(&cx.tys.full(iid))));
        if network {
            nets = x_sema::netperm::scope(cx.w, p).into_iter().map(|pattern| x_xir::Net { pattern, pos: x_xir::Pos::default() }).collect();
        }
        let client = need_decls.iter().any(|(_, t, ..)| matches!(t, Ty::Iface(iid) if x_xir::is_net_client(&cx.tys.full(iid))));
        if client {
            keys = x_sema::netperm::keys(cx.w, p).into_iter().map(|name| x_xir::Key { name, pos: x_xir::Pos::default() }).collect();
        }
        listens = x_sema::netperm::listens_of(cx.w, p, &s.name.name)
            .into_iter()
            .map(|l| x_xir::Listen { addr: l.addr.clone(), key: l.key.clone(), pos: x_xir::Pos::default() })
            .collect();
    }
    let st = cx.st.take().expect("set just now");
    let kr = |(k, n): (String, String)| x_xir::KeyRef { key: k, name: n, pos: x_xir::Pos::default() };
    cx.unit.types = types;
    cx.unit.ifaces = ifaces.into_values().collect();
    cx.unit.membranes = membranes.into_values().collect();
    cx.unit.strand = Some(x_xir::Strand {
        name: full,
        version: s.version as u32,
        state: x_xir::Frame { size: up(st.state_end, st.state_align), align: st.state_align },
        needs: needs_out,
        gives: gives_out,
        weave: Some(x_xir::Step { func: weave_name, frame: weave_frame, pos: x_xir::Pos::default() }),
        durings,
        tools,
        acts: st.acts.into_iter().map(kr).collect(),
        writes: st.writes.into_iter().map(kr).collect(),
        // 没有字段、也没有隐藏位置的线（xir.md 13.8）：宿主可以让它的多个激活同时执行。
        stateless: cx.v2 && st.state_end == 0,
        keeps,
        migrates,
        fields: table,
        nets,
        keys,
        listens,
        pos: x_xir::Pos::default(),
    });
}

/// v0.2：keep 表和 migrate 表，以及它们的 `entry` 函数（xir.md 6.3）。返回两张表和要写进类型表的类型。
fn keep_tables(cx: &mut Cx, s: &ast::Strand) -> (Vec<x_xir::Keep>, Vec<x_xir::Migrate>, Vec<Ty>) {
    let full = cx.st.as_ref().expect("in a strand").full.clone();
    let mut keeps = Vec::new();
    let mut types = Vec::new();
    let mut shapes: HashMap<String, String> = HashMap::new();
    for mem in &s.members {
        let MemberKind::Keep(k) = &mem.kind else { continue };
        let n = k.name.name.clone();
        let st = cx.st.as_ref().expect("in a strand");
        let (Some((off, t)), Some(&flag)) = (st.fields.get(&n).cloned(), st.keep_flags.get(&n)) else { continue };
        let shape = cx.tys.shape(&t);
        if shape.contains('?') {
            cx.diag("X1101", k.name.pos, format!("not supported yet: the type of keep `{n}`, {}, cannot be handed over when the strand is replaced", cx.tys.canon(&t)));
        }
        let lim = match k.ty.terms.as_slice() {
            [one] => one.refine.clone(),
            _ => None,
        };
        let out = format!("{full}.keep_out.{n}");
        let inp = format!("{full}.keep_in.{n}");
        lower_keep_out(cx, &out, off, &t);
        lower_keep_in(cx, &inp, &n, off, flag, &t, lim);
        keeps.push(x_xir::Keep { name: n.clone(), ty: cx.tys.canon(&t), at: off, flag, shape: shape.clone(), out, inp, pos: x_xir::Pos::default() });
        shapes.insert(n, shape);
        types.push(t);
    }
    let mut migrates: Vec<x_xir::Migrate> = Vec::new();
    for (i, mem) in s.members.iter().enumerate() {
        let MemberKind::Migrate(mg) = &mem.kind else { continue };
        let n = mg.keep.name.clone();
        let Some(keep_shape) = shapes.get(&n).cloned() else { continue };
        let job = Job::Migrate { idx: i };
        let (sig, _) = cx.job_sig(&job);
        let Some((_, from)) = sig.params.first().cloned() else { continue };
        let shape = cx.tys.shape(&from);
        if shape == keep_shape {
            cx.diag("X1103", mg.from.pos, format!("the source of migrate `{n}`, {}, has the same structure as the current type of the keep, so the value is handed over as it is and this migrate is never used", cx.tys.canon(&from)));
            continue;
        }
        if migrates.iter().any(|m| m.keep == n && m.shape == shape) {
            cx.diag("X1103", mg.from.pos, format!("keep `{n}` has two migrates whose sources have the same structure"));
            continue;
        }
        let target = cx.want(job);
        let (off, flag) = {
            let st = cx.st.as_ref().expect("in a strand");
            (st.fields[&n].0, st.keep_flags[&n])
        };
        let lim = s.members.iter().find_map(|m| match &m.kind {
            MemberKind::Keep(k) if k.name.name == n => match k.ty.terms.as_slice() {
                [one] => one.refine.clone(),
                _ => None,
            },
            _ => None,
        });
        let func = format!("{target}.entry");
        lower_migrate_entry(cx, &func, &target, &sig, &n, off, flag, lim);
        migrates.push(x_xir::Migrate { keep: n, shape, func, pos: x_xir::Pos::default() });
        types.push(from);
    }
    (keeps, migrates, types)
}

/// keep 的 `out`：把状态区里的值深复制到 `ret`，堆上的部分归这次调用的主人（宿主拿它当快照，xir.md 6.3）。
fn lower_keep_out(cx: &mut Cx, name: &str, off: u64, t: &Ty) {
    let (b, ps) = FB::new(name, FuncKind::Entry, vec![MType::Ptr, MType::Ptr, MType::Ptr], vec![MType::I32]);
    let (this, ret) = (ps[0], ps[2]);
    let mut fl = Fl::new(cx, b, Ty::Unit, RetMode::Zero, Own::Call);
    let a = fl.b.padd(this, off as i64);
    let v = fl.load_val(a, t);
    let o = fl.own_value(Own::Call);
    let c = fl.clone_val_to(o, v, t);
    fl.store_val(ret, c, t);
    let z = fl.b.i32(0);
    fl.b.ret(&[z]);
    add(fl);
}

/// keep 的 `in`：检查限制，把 `args` 指向的值深复制进状态区（归线的主人），设上标志。
fn lower_keep_in(cx: &mut Cx, name: &str, keep: &str, off: u64, flag: u64, t: &Ty, lim: Option<ast::Refine>) {
    let (b, ps) = FB::new(name, FuncKind::Entry, vec![MType::Ptr, MType::Ptr, MType::Ptr], vec![MType::I32]);
    let (this, args) = (ps[0], ps[1]);
    let mut fl = Fl::new(cx, b, Ty::Unit, RetMode::Zero, Own::Call);
    check_limits(&mut fl, &[(keep.to_string(), t.clone())], &[lim], args, "keep");
    let v = fl.load_val(args, t);
    store_keep(&mut fl, this, off, flag, v, t);
    let z = fl.b.i32(0);
    fl.b.ret(&[z]);
    add(fl);
}

/// `migrate` 的 `entry`：`args` 指向旧结构的值，调用 migrate 的体，结果检查限制后存进状态区，设上标志。
#[allow(clippy::too_many_arguments)]
fn lower_migrate_entry(cx: &mut Cx, name: &str, target: &str, sig: &Signature, keep: &str, off: u64, flag: u64, lim: Option<ast::Refine>) {
    let (b, ps) = FB::new(name, FuncKind::Entry, vec![MType::Ptr, MType::Ptr, MType::Ptr], vec![MType::I32]);
    let (this, args) = (ps[0], ps[1]);
    let mut fl = Fl::new(cx, b, Ty::Unit, RetMode::Zero, Own::Call);
    let mut vals = Vec::new();
    if let Some((_, from)) = sig.params.first() {
        match fl.repr(from) {
            Repr::Zero => {}
            Repr::Scalar(m) => vals.push(fl.b.load(m, args, 0)),
            Repr::Mem => vals.push(args),
        }
    }
    let abi = fl.abi(sig);
    let ret = &sig.ret;
    let slot = if abi.out {
        let i = fl.cx.tys.info(ret);
        let s = fl.b.slot(i.size(), i.align());
        vals.insert(0, s);
        Some(s)
    } else {
        None
    };
    let rs = fl.b.call(target, &vals, &abi.rets);
    let v = match (slot, rs.first()) {
        (Some(s), _) => Val::M(s),
        (None, Some(&r)) => Val::S(r),
        (None, None) => Val::Z,
    };
    let p = fl.to_mem(v, ret);
    check_limits(&mut fl, &[(keep.to_string(), ret.clone())], &[lim], p, "keep");
    let v = fl.load_val(p, ret);
    store_keep(&mut fl, this, off, flag, v, ret);
    let z = fl.b.i32(0);
    fl.b.ret(&[z]);
    add(fl);
}

fn store_keep(fl: &mut Fl, this: Value, off: u64, flag: u64, v: Val, t: &Ty) {
    let o = fl.own_value(Own::Strand);
    let c = fl.clone_val_to(o, v, t);
    let a = fl.b.padd(this, off as i64);
    fl.store_val(a, c, t);
    let one = fl.b.i8(1);
    fl.b.store(one, this, flag as i64);
}

pub(crate) fn iface_decl(cx: &mut Cx, iid: &TypeId, major: u64, out: &mut BTreeMap<String, x_xir::Iface>, types: &mut Vec<Ty>) {
    let name = cx.tys.full(iid);
    if out.contains_key(&name) {
        return;
    }
    let mut members = Vec::new();
    for (n, sig) in cx.tys.q.iface_members(iid) {
        types.extend(sig.params.iter().map(|(_, t)| t.clone()));
        types.push(sig.ret.clone());
        members.push(x_xir::IfaceMember {
            kind: if sig.act { x_xir::MemberKind::Act } else { x_xir::MemberKind::Fn },
            name: n,
            params: sig.params.iter().map(|(p, t)| (p.clone(), cx.tys.canon(t))).collect(),
            ret: cx.tys.canon(&sig.ret),
            pay: sig.pay,
            fire: sig.fire,
            commutes: sig.commutes,
            pos: x_xir::Pos::default(),
        });
    }
    // xir 0.1 没有 `remote`（remote.md 第 7 节），接口照常在本机使用。
    let remote = cx.v2 && cx.tys.q.def(iid.m, &iid.name).is_some_and(|d| matches!(cx.tys.q.item(&d), ItemKind::Interface(i) if i.remote));
    out.insert(name.clone(), x_xir::Iface { name, major: major as u32, remote, members, pos: x_xir::Pos::default() });
}

fn membrane_decl(cx: &mut Cx, mid: &TypeId, major: u64, out: &mut BTreeMap<String, x_xir::Membrane>, types: &mut Vec<Ty>) {
    let name = cx.tys.full(mid);
    if out.contains_key(&name) {
        return;
    }
    let Some(d) = cx.tys.q.def(mid.m, &mid.name) else { return };
    let ItemKind::Membrane(mb) = cx.tys.q.item(&d) else { return };
    let mut fields = Vec::new();
    for f in &mb.fields {
        let t = cx.tys.q.conv(d.file, &f.ty, &[]);
        types.push(t.clone());
        let offset = crate::expr::parse_int(&f.offset).unwrap_or(0) as u64;
        let access = match f.access {
            ast::Access::Read => x_xir::Access::Read,
            ast::Access::Write => x_xir::Access::Write,
            ast::Access::WriteLayered => x_xir::Access::WriteLayered,
        };
        fields.push(x_xir::MembraneField { name: f.name.name.clone(), ty: cx.tys.canon(&t), offset, access, pos: x_xir::Pos::default() });
    }
    out.insert(name.clone(), x_xir::Membrane { name, major: major as u32, source: mb.source.clone(), fields, pos: x_xir::Pos::default() });
}

/// 类型表：签名里出现的自己定义的类型，以及它们里面用到的自己定义的类型。
pub(crate) fn type_table(cx: &mut Cx, roots: &[Ty]) -> Vec<x_xir::TypeDecl> {
    let mut seen: BTreeMap<String, x_xir::TypeDecl> = BTreeMap::new();
    let mut stack: Vec<Ty> = roots.to_vec();
    while let Some(t) = stack.pop() {
        match &t {
            Ty::List(x) | Ty::Opt(x) | Ty::Preview(x) | Ty::Range(x) => stack.push((**x).clone()),
            Ty::Map(a, b) | Ty::Res(a, b) => {
                stack.push((**a).clone());
                stack.push((**b).clone());
            }
            Ty::Union(xs) => stack.extend(xs.iter().cloned()),
            Ty::Anon(fs) => stack.extend(fs.iter().map(|(_, x)| x.clone())),
            Ty::Adt(id, args) => {
                let name = cx.tys.canon(&t);
                if seen.contains_key(&name) {
                    continue;
                }
                stack.extend(args.iter().cloned());
                let kind = match cx.tys.q.kind(id) {
                    Some(DefKind::Distinct) => {
                        let b = cx.tys.q.distinct_base(id);
                        stack.push(b.clone());
                        x_xir::TypeKind::Distinct { base: cx.tys.canon(&b) }
                    }
                    _ => {
                        let info = cx.tys.info(&t);
                        let fl = |cx: &mut Cx, f: &crate::layout::Field| x_xir::FieldLayout { name: f.name.clone(), ty: cx.tys.canon(&f.ty), offset: f.offset() };
                        match info.shape.clone() {
                            Shape::Record(fs) => {
                                stack.extend(fs.iter().map(|f| f.ty.clone()));
                                x_xir::TypeKind::Record { size: info.size(), align: info.align(), fields: fs.iter().map(|f| fl(cx, f)).collect() }
                            }
                            Shape::Tagged { variants, .. } => {
                                let mut vs = Vec::new();
                                for (n, fs) in &variants {
                                    stack.extend(fs.iter().map(|f| f.ty.clone()));
                                    vs.push(x_xir::Variant { name: n.clone(), fields: fs.iter().map(|f| fl(cx, f)).collect() });
                                }
                                x_xir::TypeKind::Choice { size: info.size(), align: info.align(), variants: vs }
                            }
                            _ => continue,
                        }
                    }
                };
                seen.insert(name.clone(), x_xir::TypeDecl { name, kind, pos: x_xir::Pos::default() });
            }
            _ => {}
        }
    }
    seen.into_values().collect()
}
