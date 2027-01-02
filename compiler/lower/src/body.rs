//! 函数体的降级：局部名字、值与位置、语句、控制流、`match`、`?`。表达式见 expr.rs，效应见 effects.rs。

use std::collections::{HashMap, HashSet};

use x_sema::ty::{prelude_err, Ty};
use x_sema::typed::{key, Callee, PatRef};
use x_syntax::ast::{self, Arm, ArmBody, Block, Cond, ConstDecl, Expr, ExprKind, Ident, Pattern, Pos, Stmt, StmtKind, StrSeg, Type};
use x_xir::{BinaryOp, FloatCC, Host, IntCC, MType, Op, Term, Value};

use crate::build::{Bid, FB};
use crate::cx::{Cx, UNSUPPORTED};
use crate::layout::{Repr, Shape};

/// 一个值在 SSA 里的样子。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Val {
    /// 大小为 0 的值。
    Z,
    /// 机器值。
    S(Value),
    /// 内存里的值：它的地址。
    M(Value),
}

/// 表达式的值，以及它从哪里来。
#[derive(Debug, Clone, Copy)]
pub struct V {
    pub v: Val,
    /// 值就是某个可修改位置的当前内容（之后可能被改掉）：要长期留下时先复制。
    pub place: bool,
    /// 新造出来的值，不和任何名字共用数据：放进可修改的位置时不用再复制。
    pub fresh: bool,
}

impl V {
    pub fn tmp(v: Val) -> V {
        V { v, place: false, fresh: false }
    }
    pub fn fresh(v: Val) -> V {
        V { v, place: false, fresh: true }
    }
    pub fn z() -> V {
        V::fresh(Val::Z)
    }
}

/// 在哪个主人名下分配。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Own {
    /// 这次调用的临时主人。
    Call,
    /// 线的主人（织入体、`during`、线的字段）。
    Strand,
    /// 给定的主人。
    V(Value),
}

/// 局部名字放在哪里。
#[derive(Debug, Clone)]
pub enum Local {
    /// 不可修改的值。
    Val(Val),
    /// 栈上的位置（`slot`）：地址。
    Var(Value),
    /// 状态机的帧里：偏移。
    Frame(u64),
    /// `var` 接收者：调用方的位置和它的主人。
    Recv { addr: Value, owner: Value },
}

#[derive(Debug, Clone)]
pub struct Bind {
    pub name: String,
    pub local: Local,
    pub ty: Ty,
    pub mutable: bool,
    /// 声明时写的类型，带着范围或长度限制时才有：以后赋值时要查（limits.rs）。
    pub limit: Option<std::rc::Rc<Type>>,
    /// `var` 的字符串，后面有 `set s = "\{s}…"`：接在后面写的构造器（24 字节，见 `append`）。
    pub grow: Option<Value>,
    /// 声明在第几层循环里（rounds.rs）。
    pub level: usize,
    /// `const` 的内容不和别的名字共用；以后只用一次（moves.rs）。
    pub unique: bool,
    pub once: bool,
    /// 模式绑定或迭代元素仍借着哪个位置。
    pub loan: Option<String>,
    /// 模式直接取出的盒子的原地址。只在能证明借用已经结束时拆走其中的值。
    pub piece: Option<Local>,
    /// 运行时标志。可变部分确实归本局部的主人时才允许主动归还。
    pub mine: Option<Local>,
}

/// `return` 怎么交出值。
#[derive(Debug, Clone, Copy)]
pub enum RetMode {
    /// 普通函数：机器值直接返回；内存里的值写进调用方给的地址 `out`。
    Local { out: Option<Value> },
    /// `entry` 函数：写进返回槽，返回 0。
    Slot { ptr: Value },
    /// 状态机、thunk：返回 0。
    Zero,
    /// v0.2 的 `step local` 函数：内存里的结果写进 `out`，机器值写进自己帧里的 `ret`（偏移、类型），返回 0。
    StepLocal { out: Option<Value>, ret: Option<(u64, MType)> },
    /// 不能 `return`（`together` 的分支）。
    Forbidden,
}

/// `?` 遇到错误时怎么办。
#[derive(Debug, Clone, Copy)]
pub enum TryMode {
    /// 按所在函数的返回类型返回错误。
    Return,
    /// 草稿、提交：记下原因，放弃这次调用。
    Report,
    /// `together` 的分支：把要传出的值写进 `slot`，返回 1。`report` 时写的是原因的文字（外面是草稿、提交）。
    Branch { slot: Value, report: bool },
    /// 不能用 `?`（撤销、补偿、`pay` 的 thunk 和辅助函数）。
    Forbidden,
}

/// 状态机（`step` 函数）的帧。
pub struct Frame {
    /// 帧的地址（函数的参数，支配所有的块）。
    pub ptr: Value,
    pub size: u64,
    pub align: u64,
    /// 恢复点：编号从 1 开始。
    pub resumes: Vec<Bid>,
}

/// 打开着、离开时要告诉宿主的东西：`hold` 块，正在遍历的 `many` 依赖。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Open {
    Hold,
    Many,
}

/// `trial` 的失败出口和账本位置放在哪里。
pub struct TrialCx {
    pub fail: Bid,
    pub mark: Local,
    /// 进入 `trial` 时打开着几样（[`Fl::open`]）、在第几层循环里。
    pub open: usize,
    pub level: usize,
    /// 里面的 `?` 带着错误离开时去的地方，错误放在哪里（所在函数不能写 `?` 时没有），有没有用到。
    pub broke: Bid,
    pub error: Option<Local>,
    pub broken: bool,
}

/// `"\{s}后面的"`：开头就是 `s` 自己，返回后面的部分。
fn appended<'e>(s: &str, value: &'e Expr) -> Option<&'e [StrSeg]> {
    match &value.kind {
        ExprKind::Str(segs) => match segs.split_first() {
            Some((StrSeg::Interp(x), more)) if matches!(&x.kind, ExprKind::Name(n) if n == s) => Some(more),
            _ => None,
        },
        ExprKind::Paren(x) => appended(s, x),
        _ => None,
    }
}

/// 语句里（包括里面的块）有没有 `set s = "\{s}…"`。X 不允许重名，所以同一个名字就是同一个变量。
fn appends(s: &str, stmt: &Stmt) -> bool {
    let any = |b: &Block| b.stmts.iter().any(|x| appends(s, x));
    match &stmt.kind {
        StmtKind::Set { place, value } => matches!(&place.kind, ExprKind::Name(n) if n == s) && appended(s, value).is_some(),
        StmtKind::If { arms, else_ } => arms.iter().any(|(_, b)| any(b)) || else_.as_ref().is_some_and(any),
        StmtKind::For(f) => any(&f.body),
        StmtKind::While { body, .. } | StmtKind::Hold(body) => any(body),
        StmtKind::Trial { body, otherwise } => any(body) || otherwise.as_ref().is_some_and(any),
        StmtKind::Expr { expr: Expr { kind: ExprKind::Match { arms, .. }, .. }, .. } => arms.iter().any(|a| if let ArmBody::Block(b) = &a.body { any(b) } else { false }),
        _ => false,
    }
}

/// 一个函数体的降级状态。
pub struct Fl<'x, 'a, 'c, 'w> {
    pub cx: &'x mut Cx<'a, 'c, 'w>,
    pub b: FB,
    pub subst: HashMap<String, Ty>,
    pub scopes: Vec<Vec<Bind>>,
    /// 所在函数的返回类型（`return`、`?` 用）。
    pub ret_ty: Ty,
    /// 返回类型的写法，带着限制时才有。
    pub ret_limit: Option<Type>,
    pub ret: RetMode,
    pub try_: TryMode,
    pub own: Own,
    /// 循环：`break`、`continue` 跳到哪里，进入循环时打开着几样（`open`）、几层 `trial`。
    pub loops: Vec<(Bid, Bid, usize, usize, Option<String>, usize)>,
    /// 每一层循环的主人（rounds.rs）。
    pub rounds: Vec<crate::rounds::Round>,
    /// 宿主调用的函数体、`during` 体里直接写着的语句有几层作用域。
    pub top: Option<usize>,
    pub trials: Vec<TrialCx>,
    pub frame: Option<Frame>,
    /// v0.2 的状态机（step.rs）。
    pub stepping: Option<crate::step::Stepping>,
    /// 打开着的 `hold` 和 `many` 循环，里面的在后（v0.2）。
    pub open: Vec<Open>,
    /// 线里的代码：可以访问线的字段。
    pub in_strand: bool,
    /// 调用方把返回值当作新做的（moves.rs）：交出去的值不能和别的名字共用内存。
    pub gives: bool,
    /// 正在求 `return` 的值，这些名字可以直接交出去（moves.rs）。
    pub moving: HashSet<String>,
    /// 整个换值时，右侧可以直接接收的局部名字及其主人。
    pub passing: Option<(String, Own, Local)>,
    /// 正在降级的函数体里，只用一次的 `const`（names.rs）。
    pub once: Option<HashSet<String>>,
}

impl<'x, 'a, 'c, 'w> Fl<'x, 'a, 'c, 'w> {
    pub fn new(cx: &'x mut Cx<'a, 'c, 'w>, b: FB, ret_ty: Ty, ret: RetMode, own: Own) -> Self {
        let in_strand = cx.st.is_some();
        Fl {
            cx,
            b,
            subst: HashMap::new(),
            scopes: vec![Vec::new()],
            ret_ty,
            ret_limit: None,
            ret,
            try_: TryMode::Return,
            own,
            loops: Vec::new(),
            rounds: Vec::new(),
            top: None,
            trials: Vec::new(),
            frame: None,
            stepping: None,
            open: Vec::new(),
            in_strand,
            gives: false,
            moving: HashSet::new(),
            passing: None,
            once: None,
        }
    }

    // ------------------------------------------------------------ 类型

    pub fn sub(&self, t: &Ty) -> Ty {
        t.subst(&self.subst)
    }

    /// 表达式的类型（已代入泛型参数）。
    pub fn ty_of(&self, e: &Expr) -> Ty {
        // 漏记的类型会被当成没有内容的值，程序照样编译、结果悄悄变空：测试时当场停下。
        debug_assert!(self.cx.typed.types.contains_key(&key(e)), "the type check did not record the type of this expression: {e:?}");
        self.sub(&self.cx.typed.ty(e))
    }

    /// 表达式所在位置期望的类型。
    pub fn want_of(&self, e: &Expr) -> Option<Ty> {
        self.cx.typed.want.get(&key(e)).map(|t| self.sub(t))
    }

    pub fn repr(&mut self, t: &Ty) -> Repr {
        self.cx.tys.repr(t)
    }

    pub fn size(&mut self, t: &Ty) -> u64 {
        self.cx.tys.info(t).size()
    }

    // ------------------------------------------------------------ 诊断与走不到的地方

    /// 报"降级暂不支持"，并让这里在运行时断线。返回一个占位的值。
    pub fn unsupported(&mut self, pos: Pos, what: &str, ty: &Ty) -> V {
        self.cx.diag(UNSUPPORTED, pos, format!("not supported yet: {what}"));
        let msg = format!("not supported yet: {what}");
        self.fail_text(&msg);
        // 接着降级后面的代码（实际走不到），好把其他不支持的地方也报出来。
        let c = self.b.blk("after_unsupported");
        self.b.pin(c);
        self.b.switch_to(c);
        self.dummy(ty)
    }

    /// 一个类型的占位值（只出现在走不到的代码里）。
    pub fn dummy(&mut self, ty: &Ty) -> V {
        let v = match self.repr(ty) {
            Repr::Zero => Val::Z,
            Repr::Scalar(MType::F32) => Val::S(self.b.fconst(MType::F32, 0.0)),
            Repr::Scalar(MType::F64) => Val::S(self.b.fconst(MType::F64, 0.0)),
            Repr::Scalar(MType::Ptr) => Val::S(self.b.null()),
            Repr::Scalar(t) => Val::S(self.b.iconst(t, 0)),
            Repr::Mem => {
                let i = self.cx.tys.info(ty);
                Val::M(self.b.slot(i.size(), i.align()))
            }
        };
        V::fresh(v)
    }

    /// 字符串常量的地址和字节数。
    pub fn text(&mut self, s: &str) -> (Value, Value) {
        let d = self.cx.data(s.as_bytes(), true);
        let p = self.b.data(&d);
        let n = self.b.i64(s.len() as i128);
        (p, n)
    }

    /// 以 `fail` 结束当前块（断线）。
    pub fn fail_text(&mut self, msg: &str) {
        if !self.b.live() {
            return;
        }
        let (p, n) = self.text(msg);
        self.b.term_dead(Term::Fail { text: p, len: n });
    }

    // ------------------------------------------------------------ 主人

    pub fn owner(&mut self) -> Value {
        self.own_value(self.own)
    }

    pub fn own_value(&mut self, o: Own) -> Value {
        match o {
            Own::Call => self.b.host1(Host::OwnerCall),
            Own::Strand => self.b.host1(Host::OwnerStrand),
            Own::V(v) => v,
        }
    }

    // ------------------------------------------------------------ 作用域

    pub fn push(&mut self) {
        self.scopes.push(Vec::new());
    }

    pub fn pop(&mut self) {
        self.scopes.pop();
    }

    pub fn lookup(&self, n: &str) -> Option<Bind> {
        for sc in self.scopes.iter().rev() {
            if let Some(b) = sc.iter().rev().find(|b| b.name == n) {
                return Some(b.clone());
            }
        }
        None
    }

    pub fn bind(&mut self, name: &str, local: Local, ty: Ty, mutable: bool) {
        let level = self.rounds.len();
        self.scopes.last_mut().expect("at least one scope").push(Bind { name: name.to_string(), local, ty, mutable, limit: None, grow: None, level, unique: false, once: false, loan: None, piece: None, mine: None });
    }

    /// 给一个局部名字分配存放的地方：状态机里放进帧，否则放进栈上的位置。
    pub fn storage(&mut self, ty: &Ty) -> Local {
        let i = self.cx.tys.info(ty);
        if let Some(fr) = &mut self.frame {
            let off = crate::layout::up(fr.size, i.align());
            fr.size = off + i.size();
            fr.align = fr.align.max(i.align());
            return Local::Frame(off);
        }
        Local::Var(self.b.slot(i.size(), i.align()))
    }

    /// 局部名字在内存里的地址（`Val` 没有地址）。
    pub fn local_addr(&mut self, l: &Local) -> Option<Value> {
        match l {
            Local::Val(_) => None,
            Local::Var(a) => Some(*a),
            Local::Frame(off) => {
                let fp = self.frame.as_ref().expect("local names in a frame only appear in a state machine").ptr;
                Some(self.b.padd(fp, *off as i64))
            }
            Local::Recv { addr, .. } => Some(*addr),
        }
    }

    /// 绑定一个不可修改的名字（`const`、匹配里的绑定等）。值会被保留下来：来自可修改的位置时先复制。
    pub fn bind_const(&mut self, name: &str, ty: &Ty, v: V) {
        let val = self.settle(v, ty);
        if self.frame.is_some() {
            let l = self.storage(ty);
            let a = self.local_addr(&l).expect("it has an address in the frame");
            self.store_val(a, val, ty);
            self.bind(name, l, ty.clone(), false);
        } else {
            self.bind(name, Local::Val(val), ty.clone(), false);
        }
        if (v.fresh || v.place) && self.cx.v2 && self.cx.tys.has_mut_heap(ty) {
            let once = self.once.as_ref().is_some_and(|o| o.contains(name));
            if let Some(b) = self.scopes.last_mut().and_then(|s| s.last_mut()) {
                (b.unique, b.once) = (true, once);
            }
        }
    }

    /// 绑定一个可修改的名字（`var`）。
    pub fn bind_var(&mut self, name: &str, ty: &Ty, v: V, value: &Expr) {
        let l = self.storage(ty);
        let a = self.local_addr(&l).expect("a name that can change has an address");
        let val = self.owned(v, ty);
        self.store_val(a, val, ty);
        self.bind(name, l, ty.clone(), true);
        if self.cx.v2 && self.cx.tys.has_mut_heap(ty) {
            // owned 复制过的值和直接构造的容器归自己。仅凭 fresh 不能判断主人。
            let mine = self.flag(!v.fresh || self.local_constructor(value));
            self.scopes.last_mut().unwrap().last_mut().unwrap().mine = Some(mine);
        }
    }

    fn local_constructor(&self, value: &Expr) -> bool {
        match &value.kind {
            ExprKind::Paren(x) => self.local_constructor(x),
            _ if matches!(self.cx.typed.refs.get(&key(value)), Some(x_sema::typed::Ref::None | x_sema::typed::Ref::Variant { .. })) => true,
            ExprKind::List(xs) => xs.iter().all(|x| self.local_constructor(x)),
            ExprKind::Record { fields, rest: None, .. } => fields.iter().all(|(_, x)| self.local_constructor(x)),
            ExprKind::Call { args, .. } if matches!(self.cx.typed.calls.get(&key(value)), Some(Callee::Variant { .. })) => {
                args.iter().all(|a| self.local_constructor(&a.value))
            }
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Char(_) | ExprKind::Bool(_) => true,
            _ => matches!(self.cx.typed.calls.get(&key(value)), Some(Callee::Prelude(n)) if n == "Map.new" || n == "copy"),
        }
    }

    /// 同层写入时，fresh 的内容可能来自外层或线（如 pop、remove）。保留转交，
    /// 但整个容器在下次整换前都不能按本层的主人提前释放。跨层写入由 placed 重新安置。
    pub fn note_part(&mut self, base: &Expr, value: &Expr, v: V, ty: &Ty) {
        if !v.fresh || !self.cx.tys.has_mut_heap(ty) || self.local_constructor(value) {
            return;
        }
        let Some(root) = crate::steady::root(self, base).and_then(|n| self.lookup(n)) else { return };
        if root.level == self.rounds.len() {
            if let Some(mine) = root.mine {
                self.set_flag(&mine, false);
            }
        }
    }

    /// 读一个局部名字。
    pub fn read_local(&mut self, b: &Bind) -> V {
        match &b.local {
            Local::Val(v) => V { v: *v, place: b.loan.is_some(), fresh: false },
            l => {
                let a = self.local_addr(l).expect("it has an address");
                let v = self.load_val(a, &b.ty);
                V { v, place: b.mutable || b.loan.is_some(), fresh: false }
            }
        }
    }

    // ------------------------------------------------------------ 值的读写与复制

    pub fn load_val(&mut self, addr: Value, ty: &Ty) -> Val {
        match self.repr(ty) {
            Repr::Zero => Val::Z,
            Repr::Scalar(t) => Val::S(self.b.load(t, addr, 0)),
            Repr::Mem => Val::M(addr),
        }
    }

    pub fn store_val(&mut self, addr: Value, v: Val, ty: &Ty) {
        match (self.repr(ty), v) {
            (Repr::Zero, _) | (_, Val::Z) => {}
            (Repr::Scalar(_), Val::S(x)) => self.b.store(x, addr, 0),
            (Repr::Mem, Val::M(src)) => {
                let n = self.size(ty);
                if src != addr {
                    self.b.memcpy(addr, src, n);
                }
            }
            (Repr::Scalar(t), Val::M(src)) => {
                let x = self.b.load(t, src, 0);
                self.b.store(x, addr, 0);
            }
            (Repr::Mem, Val::S(_)) => {}
        }
    }

    /// 让值有一个内存地址（机器值先放进栈上的位置）。
    pub fn to_mem(&mut self, v: Val, ty: &Ty) -> Value {
        match v {
            Val::M(a) => a,
            Val::S(x) => {
                let i = self.cx.tys.info(ty);
                let s = self.b.slot(i.size(), i.align());
                self.b.store(x, s, 0);
                s
            }
            Val::Z => self.b.slot(1, 1),
        }
    }

    /// 把 `src` 处的值完整复制到 `dst`：堆上的部分在主人 `owner` 名下另做一份。
    pub fn deep_copy(&mut self, owner: Value, dst: Value, src: Value, ty: &Ty) {
        if self.cx.tys.has_heap(ty) {
            let f = self.helper_clone(ty);
            self.b.call(&f, &[owner, dst, src], &[]);
        } else {
            let n = self.size(ty);
            if n > 0 {
                self.b.memcpy(dst, src, n);
            }
        }
    }

    /// 深复制一个值，得到一个新的值（在当前的主人名下）。
    pub fn clone_val(&mut self, v: Val, ty: &Ty) -> Val {
        if !self.cx.tys.has_heap(ty) {
            return match v {
                Val::M(a) => {
                    let i = self.cx.tys.info(ty);
                    let s = self.b.slot(i.size(), i.align());
                    self.b.memcpy(s, a, i.size());
                    Val::M(s)
                }
                other => other,
            };
        }
        let owner = self.owner();
        self.clone_val_to(owner, v, ty)
    }

    pub fn clone_val_to(&mut self, owner: Value, v: Val, ty: &Ty) -> Val {
        let i = self.cx.tys.info(ty);
        let src = self.to_mem(v, ty);
        let dst = self.b.slot(i.size(), i.align());
        self.deep_copy(owner, dst, src, ty);
        self.load_val(dst, ty)
    }

    /// 要长期保留的值：来自可修改的位置时先复制（可以就地修改的部分深复制）。
    pub fn settle(&mut self, v: V, ty: &Ty) -> Val {
        if !v.place {
            return v.v;
        }
        if self.cx.tys.has_mut_heap(ty) {
            return self.clone_val(v.v, ty);
        }
        match v.v {
            Val::M(a) => {
                let i = self.cx.tys.info(ty);
                let s = self.b.slot(i.size(), i.align());
                self.b.memcpy(s, a, i.size());
                Val::M(s)
            }
            other => other,
        }
    }

    /// 要放进可修改位置的值：除非是新造出来的，可以就地修改的部分都要复制，免得两个名字共用一份数据。
    pub fn owned(&mut self, v: V, ty: &Ty) -> Val {
        if !v.fresh && self.cx.tys.has_mut_heap(ty) {
            return self.clone_val(v.v, ty);
        }
        self.settle(v, ty)
    }

    /// 织入体、`during` 体执行到里面的 `during` 语句（spec/xir.md 12.4）。
    fn reach_during(&mut self, d: &ast::During) {
        let Some(st) = self.cx.st.as_ref() else { return };
        let mut path = st.cur_during.clone();
        path.push(d.dep.name.clone());
        let Some(inner) = st.inner_durings.get(&path).cloned() else { return };
        let mut names = std::collections::HashSet::new();
        crate::names::names_block(&d.body, &mut names);
        let mut caps = Vec::new();
        for b in self.captures(&names) {
            let i = self.cx.tys.info(&b.ty);
            let off = self.cx.st.as_mut().expect("in a strand").hidden(i.size(), i.align());
            let v = self.read_local(&b);
            let s = self.b.host1(Host::State);
            let a = self.b.padd(s, off as i64);
            if self.cx.v2 {
                // 织入体做完以后 `during` 才执行：在线的主人名下留一份。
                self.part_set(&PlaceV { addr: a, own: Own::Strand }, v, &b.ty);
            } else {
                let val = self.settle(v, &b.ty);
                self.store_val(a, val, &b.ty);
            }
            caps.push((b.name.clone(), b.ty.clone(), off));
        }
        let s = self.b.host1(Host::State);
        let one = self.b.i32(1);
        self.b.store(one, s, inner.flag as i64);
        self.cx.st.as_mut().expect("in a strand").inner_durings.insert(path, crate::cx::InnerDuring { flag: inner.flag, caps });
    }

    // ------------------------------------------------------------ 块与语句

    pub fn block(&mut self, b: &Block) {
        let top = self.once.is_none();
        if top {
            self.once = Some(crate::names::used_once(b));
        }
        let uses = self.scopes.last().filter(|scope| scope.iter().any(|x| x.piece.is_some() && x.loan.is_some()))
            .map(|_| crate::names::uses(b));
        self.push();
        for (i, s) in b.stmts.iter().enumerate() {
            if !self.b.live() {
                // 后面的语句走不到。
                break;
            }
            if !self.take_part(s, i, uses.as_ref()) {
                self.stmt(s);
            }
            self.may_grow(s, &b.stmts[i + 1..]);
        }
        self.pop();
        if top {
            self.once = None;
        }
    }

    /// 从这里开始，生成的指令来自这一行（xir.md 13.12）。返回原来的位置，做完以后放回去。
    pub fn mark(&mut self, pos: Pos) -> Option<(u32, u32)> {
        let was = self.b.at;
        if self.cx.v2 && pos.line > 0 {
            self.b.at = Some((self.cx.source(), pos.line));
        }
        was
    }

    pub fn stmt(&mut self, s: &Stmt) {
        let was = self.mark(s.pos);
        self.stmt_inner(s);
        self.b.at = was;
    }

    fn stmt_inner(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Unpack { pat, value } => {
                let t = self.ty_of(value);
                let v = self.expr(value);
                let v = self.settle(v, &t);
                let here = self.b.cur();
                let fail = self.b.blk("bad_unpack");
                self.b.switch_to(fail);
                self.fail_text("unreachable record pattern");
                self.b.switch_to(here);
                self.pattern(pat, v, None, &t, fail);
            }
            StmtKind::Const(c) => self.const_decl(c),
            StmtKind::Var { name, ty: written, value } => {
                let ty = self.sub(&self.cx.typed.binds.get(&key(name)).cloned().unwrap_or_else(|| self.cx.typed.ty(value)));
                let v = self.expr_to(value, &ty);
                let limit = written.as_ref().filter(|t| crate::limits::has_refine(t));
                self.check_written(v.v, &ty, limit, &format!("`{}`", name.name));
                self.bind_var(&name.name, &ty, v, value);
                if let (Some(t), Some(b)) = (limit, self.scopes.last_mut().and_then(|s| s.last_mut())) {
                    b.limit = Some(std::rc::Rc::new(t.clone()));
                }
            }
            StmtKind::Set { place, value } => self.set(place, value),
            StmtKind::RevAssign { place, value } => self.rev_assign(place, value),
            StmtKind::If { arms, else_ } => self.if_(arms, else_.as_ref()),
            StmtKind::For(f) => self.for_(f),
            StmtKind::While { label, cond, body } => {
                let fresh = self.can_fresh(body);
                if fresh {
                    self.own_names();
                }
                self.enter_round();
                let exit = self.b.blk("wend");
                let from = self.b.blocks.len();
                let head = self.b.blk("while");
                let bodyb = self.b.blk("do");
                self.b.jump(head, &[]);
                self.b.switch_to(head);
                self.next_round(fresh);
                self.push();
                self.cond_to(cond, bodyb, exit, |me| me.changed_by_block(body));
                self.push_loop(exit, head, label);
                self.block(body);
                self.loops.pop();
                self.pop();
                self.b.jump(head, &[]);
                self.b.switch_to(exit);
                self.leave_round(from);
            }
            StmtKind::Trial { body, otherwise } => self.trial(body, otherwise.as_ref(), s.pos),
            // xir 0.1 里等待都是阻塞的，本来就不交出执行权，`hold` 等于普通的块。
            // xir 0.2 写成 host.hold / host.hold_end，从块里提前离开时也配对（xir.md 13.7）。
            StmtKind::Hold(b) => {
                if self.cx.v2 {
                    self.b.op0(Op::Host(Host::Hold));
                    self.open.push(Open::Hold);
                    self.block(b);
                    self.open.pop();
                    if self.b.live() {
                        self.b.op0(Op::Host(Host::HoldEnd));
                    }
                } else {
                    self.block(b);
                }
            }
            // `during` 块各自降成一个状态机（strand.rs）。这里只记下"执行到了"，并把内层用到的局部名字存进状态区。
            StmtKind::During(d) => self.reach_during(d),
            StmtKind::Return(v) => self.return_(v.as_ref(), s.pos),
            StmtKind::Break(label) | StmtKind::Continue(label) => {
                let target = self.loops.iter().rev().find(|lp| label.as_ref().is_none_or(|id| lp.4.as_ref() == Some(&id.name)));
                if let Some(&(brk, cont, h, t, _, depth)) = target {
                    self.pass_trials(t);
                    self.close(h);
                    self.quit_rounds(depth);
                    self.b.jump(if matches!(s.kind, StmtKind::Break(_)) { brk } else { cont }, &[]);
                } else {
                    self.fail_text("no matching loop");
                }
            }
            StmtKind::Require(e) => {
                let c = self.cond(e);
                let fail = self.trials.last().map(|t| (t.fail, t.open, t.level));
                match fail {
                    Some((f, h, level)) if h < self.open.len() || level < self.rounds.len() => {
                        // 跳到 `trial` 的失败出口之前，先关掉 `trial` 里面打开的，离开里面的循环。
                        let ok = self.b.blk("required");
                        let bad = self.b.blk("require_failed");
                        self.b.brif(c, ok, &[], bad, &[]);
                        self.b.switch_to(bad);
                        self.close(h);
                        self.quit_rounds(level);
                        self.b.jump(f, &[]);
                        self.b.switch_to(ok);
                    }
                    Some((f, ..)) => {
                        let ok = self.b.blk("required");
                        self.b.brif(c, ok, &[], f, &[]);
                        self.b.switch_to(ok);
                    }
                    None => {
                        self.unsupported(s.pos, "`require` outside `trial`", &Ty::Unit);
                    }
                }
            }
            StmtKind::Expect(e) => {
                if self.cx.tc.is_some() {
                    self.expect_stmt(e);
                } else {
                    self.unsupported(s.pos, "`expect` outside a test", &Ty::Unit);
                }
            }
            StmtKind::Wait(e) => self.wait(e),
            StmtKind::Provide { key: k, value } => self.provide(k, value),
            StmtKind::Fire { action, compensate, after_quiet, bind } => self.fire(action, compensate.as_ref(), *after_quiet, bind.as_ref(), s.pos),
            StmtKind::Draft(_) | StmtKind::Apply { .. } => {
                // 只出现在工具体里，由 strand.rs 分别降成草稿和提交两个函数。
            }
            StmtKind::Expr { expr, undo } => match undo {
                Some(u) => self.do_undo(expr, u),
                None => {
                    if let ExprKind::Match { scrutinee, arms } = &expr.kind {
                        self.match_(scrutinee, arms, None, None);
                    } else {
                        self.expr(expr);
                    }
                }
            },
        }
    }

    fn const_decl(&mut self, c: &ConstDecl) {
        let ty = self.sub(&self.cx.typed.binds.get(&key(&c.name)).cloned().unwrap_or_else(|| self.cx.typed.ty(&c.value)));
        match &c.else_ {
            None => {
                let v = self.expr_to(&c.value, &ty);
                self.check_written(v.v, &ty, c.ty.as_ref(), &format!("`{}`", c.name.name));
                self.bind_const(&c.name.name, &ty, v);
            }
            Some(el) => {
                let vt = self.ty_of(&c.value);
                let v = self.expr(&c.value);
                let (ok, payload, ety) = self.unwrap_parts(v, &vt);
                let okb = self.b.blk("got");
                let bad = self.b.blk("else");
                self.b.brif(ok, okb, &[], bad, &[]);
                self.b.switch_to(bad);
                self.push();
                if let Some(bn) = &el.binding {
                    match &ety {
                        Some(et) => {
                            let ev = self.payload_err(v, &vt);
                            self.bind_const(&bn.name, et, V { v: ev, place: v.place, fresh: false });
                        }
                        None => self.bind(&bn.name, Local::Val(Val::Z), Ty::Unknown, false),
                    }
                }
                self.block(&el.body);
                self.pop();
                if self.b.live() {
                    self.fail_text("the else block reached its end");
                }
                self.b.switch_to(okb);
                let inner = self.inner_of(&vt);
                let pv = V { v: payload, place: v.place, fresh: v.fresh };
                let pv = self.coerce(pv, &inner, &ty);
                self.check_written(pv.v, &ty, c.ty.as_ref(), &format!("`{}`", c.name.name));
                self.bind_const(&c.name.name, &ty, pv);
            }
        }
    }

    /// 字段与分支共用的读入口。取可写位置时仍用原盒子，part_set 只替换内容。
    pub fn part_addr(&mut self, base: Value, off: u64, boxed: bool) -> Value {
        let p = self.b.padd(base, off as i64);
        if boxed { self.b.load(MType::Ptr, p, 0) } else { p }
    }

    /// 初次写入，返回调用方必须写满的位置。也用于让解码器直接写进新盒子。
    pub fn part_put(&mut self, base: Value, off: u64, own: Own, ty: &Ty) -> Value {
        let p = self.b.padd(base, off as i64);
        if !self.cx.tys.q.boxed(ty) { return p }
        let owner = self.own_value(own);
        let lay = self.cx.tys.info(ty);
        let addr = self.b.alloc(owner, lay.size(), lay.align());
        self.b.store(addr, p, 0);
        addr
    }

    /// `Option` / `Result` 的值：是否有值（`some` / `ok`），以及里面的值。
    pub fn unwrap_parts(&mut self, v: V, ty: &Ty) -> (Value, Val, Option<Ty>) {
        let addr = self.to_mem(v.v, ty);
        let tag = self.b.load(MType::I32, addr, 0);
        let (want, inner, ety) = match ty {
            Ty::Opt(x) => (1, (**x).clone(), None),
            Ty::Res(x, e) => (0, (**x).clone(), Some((**e).clone())),
            _ => (0, Ty::Unknown, None),
        };
        let w = self.b.i32(want);
        let ok = self.b.icmp(IntCC::Eq, tag, w);
        let p = self.payload_off(ty);
        let val = if self.cx.tys.q.boxed(&inner) {
            // 另一支的载荷可能更短，只有 some / ok 含这个指针。
            let have = self.b.blk("present");
            let (end, args) = self.b.block("payload", &[MType::Ptr]);
            let null = self.b.null();
            self.b.brif(ok, have, &[], end, &[null]);
            self.b.switch_to(have);
            let a = self.part_addr(addr, p, true);
            self.b.jump(end, &[a]);
            self.b.switch_to(end);
            Val::M(args[0])
        } else {
            let pa = self.part_addr(addr, p, false);
            self.load_val(pa, &inner)
        };
        (ok, val, ety)
    }

    pub fn inner_of(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::Opt(x) | Ty::Res(x, _) => (**x).clone(),
            _ => Ty::Unknown,
        }
    }

    /// `Result` 的错误部分。
    pub fn payload_err(&mut self, v: V, ty: &Ty) -> Val {
        let Ty::Res(_, e) = ty else { return Val::Z };
        let e = (**e).clone();
        let addr = self.to_mem(v.v, ty);
        let p = self.payload_off(ty);
        let boxed = self.cx.tys.q.boxed(&e);
        let pa = self.part_addr(addr, p, boxed);
        self.load_val(pa, &e)
    }

    pub fn payload_off(&mut self, ty: &Ty) -> u64 {
        match &self.cx.tys.info(ty).shape {
            Shape::Tagged { payload, .. } => *payload,
            _ => 0,
        }
    }

    /// 条件：`Bool` 的值（`i8`）。
    pub fn cond(&mut self, e: &Expr) -> Value {
        match self.expr(e).v {
            Val::S(x) => x,
            _ => self.b.i8(0),
        }
    }

    /// 进入成功分支时才能读到条件绑定。调用者负责它的作用域。
    fn cond_to(&mut self, c: &Cond, yes: Bid, no: Bid, during: impl FnOnce(&Self) -> x_sema::waits::Changes) {
        match c {
            Cond::Expr(e) => {
                let test = self.cond(e);
                self.b.brif(test, yes, &[], no, &[]);
                self.b.switch_to(yes);
            }
            Cond::Bind { name, value } => {
                let ty = self.ty_of(value);
                let v = self.expr(value);
                let (v, loan) = self.binding_source(v, value, &ty, during(self));
                let (ok, payload, _) = self.unwrap_parts(v, &ty);
                self.b.brif(ok, yes, &[], no, &[]);
                self.b.switch_to(yes);
                self.bind_const(&name.name, &self.inner_of(&ty), V { v: payload, place: v.place, fresh: v.fresh });
                if loan.is_some() && self.cx.tys.q.boxed(&self.inner_of(&ty)) {
                    self.note_box(payload);
                }
                self.mark_parts(loan, value);
            }
        }
    }

    fn if_(&mut self, arms: &[(Cond, Block)], else_: Option<&Block>) {
        let end = self.b.blk("endif");
        for (c, body) in arms {
            self.push();
            let then = self.b.blk("then");
            let next = self.b.blk("elif");
            self.cond_to(c, then, next, |me| me.changed_by_block(body));
            self.block(body);
            self.pop();
            self.b.jump(end, &[]);
            self.b.switch_to(next);
        }
        if let Some(b) = else_ {
            self.block(b);
        }
        self.b.jump(end, &[]);
        self.b.switch_to(end);
    }

    /// 循环变量、循环的进度放在哪里：状态机里放进帧（跨越 `wait`），否则放进栈上的位置。
    fn counter(&mut self, t: &Ty) -> (Local, Value) {
        let l = self.storage(t);
        let a = self.local_addr(&l).expect("it has an address");
        (l, a)
    }

    fn push_loop(&mut self, exit: Bid, next: Bid, label: &Option<Ident>) {
        self.loops.push((exit, next, self.open.len(), self.trials.len(), label.as_ref().map(|n| n.name.clone()), self.rounds.len()));
    }

    /// 先用无符号距离算出第一圈之后还有几圈。只有确定还要走，才改当前值。
    fn for_stride(&mut self, f: &ast::ForLoop, range: ast::ForRange<'_>) {
        let t = self.ty_of(range.lo);
        let Repr::Scalar(mt) = self.repr(&t) else { return };
        let signed = matches!(self.cx.tys.strip(&t), Ty::Int(k) if k.signed());
        let Val::S(lo) = self.expr(range.lo).v else { return };
        let Val::S(hi) = self.expr(range.hi).v else { return };
        let (by, unit) = if let Some(step) = &f.step {
            let Val::S(by) = self.expr(step).v else { return };
            let mut x = step;
            while let ExprKind::Paren(inner) = &x.kind {
                x = inner;
            }
            if let ExprKind::Int(s) = &x.kind {
                (by, crate::expr::parse_int(s) == Some(1))
            } else {
                let zero = self.b.iconst(mt, 0);
                let valid = self.b.icmp(if signed { IntCC::Sgt } else { IntCC::Ne }, by, zero);
                let (ok, bad) = (self.b.blk("stride"), self.b.blk("badstep"));
                self.b.brif(valid, ok, &[], bad, &[]);
                self.b.switch_to(bad);
                let at = self.mark(step.pos);
                self.fail_text("step must be greater than 0");
                self.b.at = at;
                self.b.switch_to(ok);
                (by, false)
            }
        } else {
            (self.b.iconst(mt, 1), true)
        };
        let (il, ia) = self.counter(&t);
        let (ll, la) = self.counter(&t);
        let (sl, sa) = self.counter(&t);
        let fresh = self.can_fresh(&f.body);
        if fresh {
            self.own_names();
        }
        self.enter_round();
        let exit = self.b.blk("endfor");
        let from = self.b.blocks.len();
        let init = self.b.blk("init");
        let head = self.b.blk("each");
        let next = self.b.blk("next");
        let more = self.b.blk("more");
        let exclusive = range.op == ast::BinOp::Range;
        let cc = match (exclusive, signed) {
            (true, true) => IntCC::Slt,
            (true, false) => IntCC::Ult,
            (false, true) => IntCC::Sle,
            (false, false) => IntCC::Ule,
        };
        let nonempty = self.b.icmp(cc, lo, hi);
        self.b.brif(nonempty, init, &[], exit, &[]);
        self.b.switch_to(init);
        let last = if exclusive {
            let one = self.b.iconst(mt, 1);
            self.b.bin(BinaryOp::Isub, hi, one)
        } else {
            hi
        };
        let span = self.b.bin(BinaryOp::Isub, last, lo);
        let left = if unit { span } else { self.b.bin(BinaryOp::Udiv, span, by) };
        self.b.store(if range.reversed { last } else { lo }, ia, 0);
        self.b.store(left, la, 0);
        self.b.store(by, sa, 0);
        self.b.jump(head, &[]);
        self.b.switch_to(head);
        self.next_round(fresh);
        self.push();
        if let Some(var) = &f.first {
            let ia = self.local_addr(&il).expect("it has an address");
            let i = self.b.load(mt, ia, 0);
            self.bind_const(&var.name, &t, V::tmp(Val::S(i)));
        }
        self.push_loop(exit, next, &f.label);
        self.block(&f.body);
        self.loops.pop();
        self.pop();
        self.b.jump(next, &[]);
        self.b.switch_to(next);
        let la = self.local_addr(&ll).expect("it has an address");
        let left = self.b.load(mt, la, 0);
        let zero = self.b.iconst(mt, 0);
        let done = self.b.icmp(IntCC::Eq, left, zero);
        self.b.brif(done, exit, &[], more, &[]);
        self.b.switch_to(more);
        let one = self.b.iconst(mt, 1);
        let left = self.b.bin(BinaryOp::Isub, left, one);
        self.b.store(left, la, 0);
        let ia = self.local_addr(&il).expect("it has an address");
        let sa = self.local_addr(&sl).expect("it has an address");
        let i = self.b.load(mt, ia, 0);
        let by = self.b.load(mt, sa, 0);
        let i = self.b.bin(if range.reversed { BinaryOp::Isub } else { BinaryOp::Iadd }, i, by);
        self.b.store(i, ia, 0);
        self.b.jump(head, &[]);
        self.b.switch_to(exit);
        self.leave_round(from);
    }

    fn for_(&mut self, f: &ast::ForLoop) {
        let (iter, body) = (&f.iter, &f.body);
        if let Some(range) = ast::for_range(iter) {
            if range.reversed || f.step.is_some() {
                return self.for_stride(f, range);
            }
            let ast::ForRange { op, lo: lhs, hi: rhs, .. } = range;
            let t = self.ty_of(lhs);
            let Repr::Scalar(mt) = self.repr(&t) else { return };
            let signed = matches!(self.cx.tys.strip(&t), Ty::Int(k) if k.signed());
            let lo = self.expr(lhs);
            let hi = self.expr(rhs);
            let (Val::S(lo), Val::S(hi)) = (lo.v, hi.v) else { return };
            let (il, ia) = self.counter(&t);
            let (hl, ha) = self.counter(&t);
            self.b.store(lo, ia, 0);
            self.b.store(hi, ha, 0);
            let fresh = self.can_fresh(body);
            if fresh {
                self.own_names();
            }
            self.enter_round();
            let exit = self.b.blk("endfor");
            let from = self.b.blocks.len();
            let head = self.b.blk("for");
            let bodyb = self.b.blk("each");
            let step = self.b.blk("next");
            self.b.jump(head, &[]);
            self.b.switch_to(head);
            let ia = self.local_addr(&il).expect("it has an address");
            let ha = self.local_addr(&hl).expect("it has an address");
            let i = self.b.load(mt, ia, 0);
            let h = self.b.load(mt, ha, 0);
            let cc = match (op, signed) {
                (ast::BinOp::Range, true) => IntCC::Slt,
                (ast::BinOp::Range, false) => IntCC::Ult,
                (_, true) => IntCC::Sle,
                (_, false) => IntCC::Ule,
            };
            let c = self.b.icmp(cc, i, h);
            self.b.brif(c, bodyb, &[], exit, &[]);
            self.b.switch_to(bodyb);
            self.next_round(fresh);
            self.push();
            if let Some(var) = &f.first {
                self.bind_const(&var.name, &t, V::tmp(Val::S(i)));
            }
            self.push_loop(exit, step, &f.label);
            self.block(body);
            self.loops.pop();
            self.pop();
            self.b.jump(step, &[]);
            self.b.switch_to(step);
            let ia = self.local_addr(&il).expect("it has an address");
            let ha = self.local_addr(&hl).expect("it has an address");
            let i = self.b.load(mt, ia, 0);
            let h = self.b.load(mt, ha, 0);
            // `a..=b` 走到 b 就结束，免得 b 是最大值时加一溢出。
            let last = self.b.icmp(IntCC::Eq, i, h);
            let more = self.b.blk("more");
            self.b.brif(last, exit, &[], more, &[]);
            self.b.switch_to(more);
            let one = self.b.iconst(mt, 1);
            let n = self.b.bin(BinaryOp::Iadd, i, one);
            self.b.store(n, ia, 0);
            self.b.jump(head, &[]);
            self.b.switch_to(exit);
            self.leave_round(from);
            return;
        }
        if let Some(k) = self.cx.typed.many.get(&x_sema::typed::key(iter)).cloned() {
            return self.for_many(f, &k);
        }
        if let Some(s) = self.chars_of(iter) {
            return self.for_chars(f, s);
        }
        // 列表和映射都顺着开始时的连续数据遍历，不依赖映射的索引。
        let lt = self.ty_of(iter);
        let (kt, et) = match self.cx.tys.strip(&lt) {
            Ty::List(et) => (None, *et),
            Ty::Map(k, v) => (Some(*k), *v),
            _ => {
                self.unsupported(iter.pos, "for only goes over a list, a map or a range", &Ty::Unit);
                return;
            }
        };
        let lv = self.expr(iter);
        // 循环体会改这个列表时（或者等待时别的调用可能改），遍历开始时的那一份。
        let mut changes = self.changed_by_block(body);
        if f.first.is_none() && f.second.is_none() {
            changes.in_place.clone_from(&changes.names);
        }
        let (lv, loan) = self.binding_source(lv, iter, &lt, changes);
        let fresh = loan.is_none() && self.can_fresh(body);
        let lv = if fresh {
            self.own_names();
            let owner = self.owner();
            V { v: self.keep_val(owner, lv.v, &lt), place: false, fresh: lv.fresh }
        } else {
            lv
        };
        let Val::S(hdr) = lv.v else { return };
        let (hl, ha) = self.counter(&Ty::Int(x_sema::ty::IntK::I64));
        let (il, ia) = self.counter(&Ty::Int(x_sema::ty::IntK::I64));
        self.b.store(hdr, ha, 0);
        let zero = self.b.i64(0);
        self.b.store(zero, ia, 0);
        self.enter_round();
        let exit = self.b.blk("endfor");
        let from = self.b.blocks.len();
        let head = self.b.blk("for");
        let bodyb = self.b.blk("each");
        let step = self.b.blk("next");
        self.b.jump(head, &[]);
        self.b.switch_to(head);
        let ha = self.local_addr(&hl).expect("it has an address");
        let ia = self.local_addr(&il).expect("it has an address");
        let hdr = self.b.load(MType::Ptr, ha, 0);
        let i = self.b.load(MType::I64, ia, 0);
        let n = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
        let c = self.b.icmp(IntCC::Slt, i, n);
        self.b.brif(c, bodyb, &[], exit, &[]);
        self.b.switch_to(bodyb);
        self.next_round(fresh);
        let map = kt.as_ref().map(|k| self.map_parts(k, &et));
        let data = self.b.load(MType::Ptr, hdr, 0);
        let es_v = match &map {
            Some(m) => m.size,
            None => {
                let es = self.size(&et);
                self.b.i64(i128::from(es))
            }
        };
        let off = self.b.bin(BinaryOp::Imul, i, es_v);
        let ea = self.b.paddv(data, off);
        self.push();
        if f.second.is_some() {
            if let Some(var) = &f.first {
                if let Some(k) = kt {
                    let key = self.load_val(ea, &k);
                    self.bind_const(&var.name, &k, V { v: key, place: lv.place, fresh: false });
                } else {
                    self.bind_const(&var.name, &Ty::Int(x_sema::ty::IntK::I64), V::tmp(Val::S(i)));
                }
            }
        }
        if let Some(var) = f.second.as_ref().unwrap_or(&f.first) {
            let addr = if let Some(m) = map { self.b.padd(ea, m.value as i64) } else { ea };
            let ev = self.load_val(addr, &et);
            self.bind_const(&var.name, &et, V { v: ev, place: lv.place, fresh: false });
        }
        self.mark_loan(loan);
        self.push_loop(exit, step, &f.label);
        self.block(body);
        self.loops.pop();
        self.pop();
        self.b.jump(step, &[]);
        self.b.switch_to(step);
        let ia = self.local_addr(&il).expect("it has an address");
        let i = self.b.load(MType::I64, ia, 0);
        let one = self.b.i64(1);
        let n = self.b.bin(BinaryOp::Iadd, i, one);
        self.b.store(n, ia, 0);
        self.b.jump(head, &[]);
        self.b.switch_to(exit);
        self.leave_round(from);
    }

    /// 遍历 `many` 的依赖（types.md 9.6，xir.md 7.9）：宿主在开始时定下名单，每一轮取下一根线，离开循环时松开。
    fn for_many(&mut self, f: &ast::ForLoop, k: &str) {
        let (iter, body) = (&f.iter, &f.body);
        if !self.cx.v2 {
            self.unsupported(iter.pos, "a `many` dependency needs xir 0.2", &Ty::Unit);
            return;
        }
        self.b.op0(Op::Host(Host::Many { key: k.to_string() }));
        self.open.push(Open::Many);
        self.enter_round();
        let exit = self.b.blk("endfor");
        let from = self.b.blocks.len();
        let head = self.b.blk("for");
        let bodyb = self.b.blk("each");
        self.b.jump(head, &[]);
        self.b.switch_to(head);
        let who = self.b.host1(Host::ManyNext);
        let zero = self.b.i64(0);
        let c = self.b.icmp(IntCC::Ne, who, zero);
        self.b.brif(c, bodyb, &[], exit, &[]);
        self.b.switch_to(bodyb);
        self.next_round(false);
        self.push();
        // 循环变量放的是宿主给的号码，只交给 host.many_call。
        if let Some(var) = &f.first {
            self.bind_const(&var.name, &Ty::Int(x_sema::ty::IntK::I64), V::tmp(Val::S(who)));
        }
        self.push_loop(exit, head, &f.label);
        self.block(body);
        self.loops.pop();
        self.pop();
        self.b.jump(head, &[]);
        self.b.switch_to(exit);
        self.leave_round(from);
        self.open.pop();
        self.b.op0(Op::Host(Host::ManyEnd));
    }

    fn trial(&mut self, body: &Block, otherwise: Option<&Block>, pos: Pos) {
        let mark = self.b.host1(Host::Trial);
        let (ml, ma) = self.counter(&Ty::Int(x_sema::ty::IntK::I64));
        self.b.store(mark, ma, 0);
        let fail = self.b.blk("trial_failed");
        let broke = self.b.blk("trial_broke");
        let end = self.b.blk("trial_end");
        // 块里可能改到的字段各留一份底，失败时放回去（grammar.md 6.3）。块执行期间不交出执行权，别人改不到它们。
        let names = self.cx.typed.trial_fields.get(&x_sema::typed::key(body)).cloned().unwrap_or_default();
        let mut saved = Vec::new();
        for name in names {
            let Some((_, ty)) = self.cx.st.as_ref().and_then(|s| s.fields.get(&name).cloned()) else { continue };
            let (l, a) = self.counter(&ty);
            let Some(p) = self.field_place(&name) else { continue };
            let o = self.owner();
            self.deep_copy(o, a, p.addr, &ty);
            saved.push((name, ty, l));
        }
        let ct = self.carrier_ty();
        let error = matches!(ct, Ty::Opt(_) | Ty::Res(..) | Ty::Str).then(|| self.storage(&ct));
        self.trials.push(TrialCx { fail, mark: ml.clone(), open: self.open.len(), level: self.rounds.len(), broke, error, broken: false });
        self.block(body);
        let error = self.trials.pop().filter(|t| t.broken).and_then(|t| t.error);
        if self.b.live() {
            let ma = self.local_addr(&ml).expect("it has an address");
            let m = self.b.load(MType::I64, ma, 0);
            self.b.op0(Op::Host(Host::TrialOk { mark: m }));
            self.b.jump(end, &[]);
        }
        self.b.switch_to(fail);
        self.undo_trial(&ml, &saved);
        if let Some(o) = otherwise {
            self.block(o);
        }
        self.b.jump(end, &[]);
        // `?` 带着错误离开：同样撤回，再把错误接着往外传（外面还有 `trial` 时也一样撤回）。
        if let Some(l) = error {
            self.b.switch_to(broke);
            self.undo_trial(&ml, &saved);
            let a = self.local_addr(&l).expect("it has an address");
            self.rethrow(a, pos);
        }
        self.b.switch_to(end);
    }

    /// 用 `return`、`break`、`continue` 离开第 `from` 层以内的 `trial`：算做成了，里到外逐层交给外面。
    fn pass_trials(&mut self, from: usize) {
        for i in (from..self.trials.len()).rev() {
            let l = self.trials[i].mark.clone();
            let a = self.local_addr(&l).expect("it has an address");
            let m = self.b.load(MType::I64, a, 0);
            self.b.op0(Op::Host(Host::TrialOk { mark: m }));
        }
    }

    /// `?` 在 `trial` 里遇到错误：把要传出去的值 `v` 存好，去最里层 `trial` 的出口撤回。不在 `trial` 里时返回 `false`。
    pub fn break_trial(&mut self, v: Val) -> bool {
        let Some(t) = self.trials.last_mut() else { return false };
        let Some(l) = t.error.clone() else { return false };
        t.broken = true;
        let (broke, open, level) = (t.broke, t.open, t.level);
        let ct = self.carrier_ty();
        let v = match self.rounds.get(level).map(|r| r.outer) {
            Some(o) => self.keep_val(o, v, &ct),
            None => v,
        };
        let a = self.local_addr(&l).expect("it has an address");
        self.store_val(a, v, &ct);
        self.close(open);
        self.quit_rounds(level);
        self.b.jump(broke, &[]);
        true
    }

    /// `trial` 没做成：撤回里面做过的 `do`，再把留了底的字段放回去。
    fn undo_trial(&mut self, mark: &Local, saved: &[(String, Ty, Local)]) {
        let ma = self.local_addr(mark).expect("it has an address");
        let m = self.b.load(MType::I64, ma, 0);
        if self.stepping.is_some() {
            // 撤销也可能等待（xir.md 13.6）：全部撤销完返回 0。
            self.wait_host(3, |c| Host::TrialUndo { mark: m, cell: Some(c) });
        } else {
            self.b.op0(Op::Host(Host::TrialUndo { mark: m, cell: None }));
        }
        // 先撤销，再放回字段：撤销的代码自己也可能改字段。
        for (name, ty, l) in saved {
            let (Some(a), Some(p)) = (self.local_addr(l), self.field_place(name)) else { continue };
            let v = V { v: self.load_val(a, ty), place: true, fresh: false };
            self.part_set(&p, v, ty);
        }
    }

    fn wait(&mut self, e: &Expr) {
        let Val::S(n) = self.expr(e).v else { return };
        if self.stepping.is_some() {
            // v0.2：用等待格等一段时间，等待中被取消就放弃这次执行。
            let r = self.wait_host(3, |c| Host::Sleep { nanos: n, cell: Some(c) });
            self.b.cancel_unless_zero(r);
        } else if let Some(fr) = &mut self.frame {
            // 状态机：定时唤醒，记下恢复点，返回 PENDING；恢复后从这里继续。
            let r = self.b.blk("resume");
            fr.resumes.push(r);
            let (fp, k) = (fr.ptr, fr.resumes.len());
            self.b.op0(Op::Host(Host::Timer { nanos: n }));
            self.b.pin(r);
            let kv = self.b.i32(k as i128);
            self.b.store(kv, fp, 0);
            let pending = self.b.i32(2);
            self.b.ret(&[pending]);
            self.b.switch_to(r);
        } else {
            // 普通函数：阻塞地等，等待中被取消就放弃这次调用。
            let r = self.b.host1(Host::Sleep { nanos: n, cell: None });
            self.b.cancel_unless_zero(r);
        }
    }

    // ------------------------------------------------------------ 位置：set 与 <~

    /// `var s: String` 后面有 `set s = "\{s}…"` 时，给它准备一个构造器。
    fn may_grow(&mut self, s: &Stmt, rest: &[Stmt]) {
        let StmtKind::Var { name, .. } = &s.kind else { return };
        if !self.cx.v2 || !self.b.live() || !rest.iter().any(|s| appends(&name.name, s)) {
            return;
        }
        if self.scopes.last().and_then(|s| s.last()).is_some_and(|b| b.name == name.name && b.ty == Ty::Str && b.limit.is_none()) {
            let h = self.b.slot(24, 8);
            if let Some(b) = self.scopes.last_mut().and_then(|s| s.last_mut()) {
                b.grow = Some(h);
            }
        }
    }

    /// `set s = "\{s}后面的"`：接在 `s` 后面写，不把前面的再复制一遍（循环里一段段拼时，总的代价和结果的长度成正比）。
    ///
    /// 构造器 `h` 是 `{ data, len, cap }`。只有 `s` 的地址和长度正好是上一次接完的样子，才能接着写：
    /// 这时长度以后的空地没有别人看得到（别的名字拿到的都是更短或一样长的一段），写进去不影响它们。
    /// 对不上时（第一次、或者 `s` 被改成了别的）就先复制一份。
    fn append(&mut self, place: &Expr, h: Value, more: &[StrSeg]) {
        let Some(p) = self.place(place) else { return };
        let owner = self.own_value(p.own);
        let (data, len) = (self.b.load(MType::Ptr, p.addr, 0), self.b.load(MType::I64, p.addr, 8));
        let (hd, hl) = (self.b.load(MType::Ptr, h, 0), self.b.load(MType::I64, h, 8));
        let (a, b) = (self.b.icmp(IntCC::Eq, data, hd), self.b.icmp(IntCC::Eq, len, hl));
        let same = self.b.bin(BinaryOp::Band, a, b);
        let fresh = self.b.blk("append_copy");
        let go = self.b.blk("append");
        self.b.brif(same, go, &[], fresh, &[]);
        self.b.switch_to(fresh);
        self.b.memset0(h, 24);
        self.call_rt("x.rt.sb_push", &[owner, h, data, len], &[]);
        self.b.jump(go, &[]);
        self.b.switch_to(go);
        self.push_segs(owner, h, more);
        let (d, n) = (self.b.load(MType::Ptr, h, 0), self.b.load(MType::I64, h, 8));
        self.b.store(d, p.addr, 0);
        self.b.store(n, p.addr, 8);
    }

    fn set(&mut self, place: &Expr, value: &Expr) {
        if let ExprKind::Name(n) = &place.kind {
            if let (Some(h), Some(more)) = (self.lookup(n).and_then(|b| b.grow), appended(n, value)) {
                self.append(place, h, more);
                return;
            }
        }
        let pt = self.ty_of(place);
        // 先求右边的值，再算位置的地址：右边的调用可能让列表换了存放的地方。
        // `set 位置 = copy(值)`：直接复制进位置的主人名下，不再另外复制。
        let inner = match &value.kind {
            ExprKind::Call { callee, args } if matches!(&callee.kind, ExprKind::Name(n) if n == "copy") && args.len() == 1 => Some(&args[0].value),
            _ => None,
        };
        let outer = self.outer_local(place);
        let dest = outer.as_ref().map(|b| self.level_own(b.level));
        let mut passed = None;
        let v = if let Some(own) = dest {
            let passing = self.cx.tys.has_mut_heap(&pt).then(|| self.transfer(place, value, own)).flatten()
                .map(|n| (n, own, self.flag(false)));
            let saved = std::mem::replace(&mut self.passing, passing);
            let v = self.towards(dest, value, &pt);
            passed = std::mem::replace(&mut self.passing, saved).map(|(_, _, flag)| flag);
            v
        } else {
            self.expr_to(inner.unwrap_or(value), &pt)
        };
        if let Some(a) = self.written_place(place) {
            self.check_written(v.v, &pt, Some(&a), &format!("`{}`", crate::limits::place_text(place)));
        }
        // 求下标时也可能改到右值所在的集合。
        let mut v = v;
        let mut target = place;
        while let ExprKind::Paren(x) = &target.kind {
            target = x;
        }
        let mut part = target;
        loop {
            part = match &part.kind {
                ExprKind::Index { base, args } => {
                    v = self.steady(v, inner.unwrap_or(value), &pt, |me| me.changed_by(args));
                    base
                }
                ExprKind::Field { base, .. } | ExprKind::Paren(base) => base,
                _ => break,
            };
        }
        if let ExprKind::Index { base, .. } = &target.kind {
            if let Ty::Map(k, val) = self.cx.tys.strip(&self.ty_of(base)) {
                let mut at = self.indexes(target);
                if let Some(crate::expr::At::Key(key)) = at.pop() {
                    if let Some(p) = self.place_at(base, &mut at.into_iter()) {
                        if let Some(a) = self.written_place(base) {
                            self.check_written(key.v, &k, crate::tools::arg_of(Some(&a), "Map", 0),
                                &format!("the key put into `{}`", crate::limits::place_text(base)));
                        }
                        self.note_part(base, value, v, &val);
                        self.map_put(base, p, key, v, &k, &val, dest.is_some());
                        return;
                    }
                }
                self.unsupported(place.pos, "assigning to this map", &Ty::Unit);
                return;
            }
        }
        let Some(p) = self.place(place) else {
            self.unsupported(place.pos, "assigning to this kind of place", &Ty::Unit);
            return;
        };
        if let Some(root) = outer {
            if matches!(target.kind, ExprKind::Name(_)) {
                self.replace_local(&root, p.addr, v.v, passed);
            } else {
                self.free_item(target, p.addr, &pt);
                self.store_val(p.addr, v.v, &pt);
            }
            return;
        }
        if let ExprKind::Name(n) = &target.kind {
            if let Some(mine) = self.lookup(n).and_then(|b| b.mine) {
                self.set_flag(&mine, !v.fresh || inner.is_some() || self.local_constructor(value));
            }
        } else {
            self.note_part(target, value, v, &pt);
        }
        if inner.is_some() {
            let src = self.to_mem(v.v, &pt);
            let i = self.cx.tys.info(&pt);
            let dst = self.b.slot(i.size(), i.align());
            let o = self.own_value(p.own);
            self.deep_copy(o, dst, src, &pt);
            self.drop_at(p.own, p.addr, &pt);
            let n = i.size();
            if n > 0 {
                self.b.memcpy(p.addr, dst, n);
            }
            return;
        }
        self.part_set(&p, v, &pt);
    }

    /// 把值写进位置：主人不是当前的主人（例如线的字段）时深复制进位置的主人名下，放掉原来的值。
    pub fn part_set(&mut self, p: &PlaceV, v: V, ty: &Ty) {
        let val = self.placed(p.own, v, ty);
        self.drop_at(p.own, p.addr, ty);
        self.store_val(p.addr, val, ty);
    }

    fn rev_assign(&mut self, place: &Expr, value: &Expr) {
        let ExprKind::Field { base, name } = &place.kind else {
            self.unsupported(place.pos, "the left side of `<~` must be a membrane field", &Ty::Unit);
            return;
        };
        let ExprKind::Name(k) = &base.kind else {
            self.unsupported(place.pos, "the left side of `<~` must be a membrane field", &Ty::Unit);
            return;
        };
        let ft = self.ty_of(place);
        let v = self.expr_to(value, &ft);
        let src = self.to_mem(v.v, &ft);
        if let Some(st) = &mut self.cx.st {
            st.writes.insert((k.clone(), name.name.clone()));
        }
        let target = x_xir::KeyRef { key: k.clone(), name: name.name.clone(), pos: x_xir::Pos::default() };
        self.b.op0(Op::Host(Host::FieldWrite { target, src }));
    }

    // ------------------------------------------------------------ return 与 ?

    /// `s.chars()` 的 `s`。
    pub fn chars_of<'e>(&self, e: &'e Expr) -> Option<&'e Expr> {
        match &e.kind {
            ExprKind::Paren(x) => self.chars_of(x),
            ExprKind::Call { callee, .. } => match (&callee.kind, self.cx.typed.calls.get(&key(e))) {
                (ExprKind::Field { base, .. }, Some(Callee::Builtin(n))) if n == "chars" => Some(base),
                _ => None,
            },
            _ => None,
        }
    }

    /// `for c in s.chars()`：一个一个解出来，不先做成列表。
    fn for_chars(&mut self, f: &ast::ForLoop, s: &Expr) {
        let body = &f.body;
        let v = self.expr(s);
        // 文字的内容不会变，只有 `host.fresh` 以后旧的内存才可能被回收。
        let fresh = self.can_fresh(body);
        let v = if fresh {
            self.own_names();
            let owner = self.owner();
            self.keep_val(owner, v.v, &Ty::Str)
        } else {
            v.v
        };
        let (p, n) = self.str_parts(v);
        let (tl, ta) = self.counter(&Ty::Str);
        let (il, ia) = self.counter(&Ty::Int(x_sema::ty::IntK::I64));
        self.b.store(p, ta, 0);
        self.b.store(n, ta, 8);
        let zero = self.b.i64(0);
        self.b.store(zero, ia, 0);
        // str_next 记字节偏移，序号另数字符。
        let index = if f.second.is_some() && f.first.is_some() {
            let (l, a) = self.counter(&Ty::Int(x_sema::ty::IntK::I64));
            self.b.store(zero, a, 0);
            Some(l)
        } else {
            None
        };
        self.enter_round();
        let exit = self.b.blk("endfor");
        let from = self.b.blocks.len();
        let head = self.b.blk("for");
        let bodyb = self.b.blk("each");
        self.b.jump(head, &[]);
        self.b.switch_to(head);
        let ta = self.local_addr(&tl).expect("it has an address");
        let ia = self.local_addr(&il).expect("it has an address");
        let i = self.b.load(MType::I64, ia, 0);
        let n = self.b.load(MType::I64, ta, 8);
        let c = self.b.icmp(IntCC::Slt, i, n);
        self.b.brif(c, bodyb, &[], exit, &[]);
        self.b.switch_to(bodyb);
        self.next_round(fresh);
        let p = self.b.load(MType::Ptr, ta, 0);
        let r = self.call_rt("x.rt.str_next", &[p, i], &[MType::I32, MType::I64]);
        self.b.store(r[1], ia, 0);
        self.push();
        if let (Some(index), Some(var)) = (&index, &f.first) {
            let a = self.local_addr(index).expect("it has an address");
            let n = self.b.load(MType::I64, a, 0);
            let one = self.b.i64(1);
            let next = self.b.bin(BinaryOp::Iadd, n, one);
            self.b.store(next, a, 0);
            self.bind_const(&var.name, &Ty::Int(x_sema::ty::IntK::I64), V::tmp(Val::S(n)));
        }
        if let Some(var) = f.second.as_ref().unwrap_or(&f.first) {
            self.bind_const(&var.name, &Ty::Char, V::fresh(Val::S(r[0])));
        }
        self.push_loop(exit, head, &f.label);
        self.block(body);
        self.loops.pop();
        self.pop();
        self.b.jump(head, &[]);
        self.b.switch_to(exit);
        self.leave_round(from);
    }

    fn return_(&mut self, v: Option<&Expr>, pos: Pos) {
        let rt = self.ret_ty.clone();
        let dest = (!self.rounds.is_empty() && self.cx.tys.has_heap(&rt)).then(|| self.level_own(0));
        let val = match v {
            Some(e) => {
                self.moving = self.return_moves(e);
                let x = self.towards(dest, e, &rt);
                self.moving.clear();
                if let Some(a) = self.ret_limit.clone() {
                    self.check_written(x.v, &rt, Some(&a), "the return value");
                }
                self.hand_over(x, &rt)
            }
            None => Val::Z,
        };
        self.finish_return(val, &rt, pos, dest.is_some());
    }

    /// 准备好要交出去的返回值。调用方当作新做的时（moves.rs），和别的名字共用的要复制一份；
    /// 在循环里面的不用，离开循环时总要复制（[`Fl::carry_out`]）。
    pub fn hand_over(&mut self, v: V, rt: &Ty) -> Val {
        if self.gives && !v.fresh && !v.place && self.rounds.is_empty() && self.cx.tys.has_mut_heap(rt) {
            return self.clone_val(v.v, rt);
        }
        self.settle(v, rt)
    }

    /// 交出返回值并结束。
    pub fn emit_return(&mut self, val: Val, rt: &Ty, pos: Pos) {
        self.finish_return(val, rt, pos, false);
    }

    pub(crate) fn finish_return(&mut self, val: Val, rt: &Ty, pos: Pos, built: bool) {
        let val = if matches!(self.ret, RetMode::Forbidden) {
            val
        } else {
            self.pass_trials(0);
            self.close(0);
            match self.ret {
                // 交给宿主的结果不能指着线的内存，见 strand.rs 的 own_result。
                RetMode::Slot { .. } if self.cx.v2 && self.rounds.is_empty() => {
                    let o = self.owner();
                    self.keep_val(o, val, rt)
                }
                _ if built => {
                    self.quit_rounds(0);
                    val
                }
                _ => self.carry_out(val, rt),
            }
        };
        match self.ret {
            RetMode::Local { out } => match (self.repr(rt), val) {
                (Repr::Scalar(_), Val::S(x)) => self.b.term_dead(Term::Return(vec![x])),
                (Repr::Scalar(_), Val::M(a)) => {
                    let Repr::Scalar(t) = self.repr(rt) else { unreachable!() };
                    let x = self.b.load(t, a, 0);
                    self.b.term_dead(Term::Return(vec![x]));
                }
                (Repr::Scalar(_), Val::Z) => {
                    // 类型不明的值（已经报过不支持）：返回一个占位的值。
                    let d = self.dummy(rt);
                    if let Val::S(x) = d.v {
                        self.b.term_dead(Term::Return(vec![x]));
                    }
                }
                (Repr::Mem, v) => {
                    if let Some(o) = out {
                        self.store_val(o, v, rt);
                    }
                    self.b.term_dead(Term::Return(vec![]));
                }
                _ => self.b.term_dead(Term::Return(vec![])),
            },
            RetMode::Slot { ptr } => {
                self.store_val(ptr, val, rt);
                let z = self.b.i32(0);
                self.b.term_dead(Term::Return(vec![z]));
            }
            RetMode::Zero => {
                if self.stepping.is_some() {
                    self.step_done();
                    return;
                }
                if let Some(fr) = &self.frame {
                    let fp = fr.ptr;
                    let z = self.b.i32(0);
                    self.b.store(z, fp, 0);
                }
                let z = self.b.i32(0);
                self.b.term_dead(Term::Return(vec![z]));
            }
            RetMode::StepLocal { out, ret } => {
                match (self.repr(rt), val, ret) {
                    (Repr::Scalar(t), v, Some((off, _))) => {
                        let x = match v {
                            Val::S(x) => x,
                            Val::M(a) => self.b.load(t, a, 0),
                            Val::Z => match self.dummy(rt).v {
                                Val::S(x) => x,
                                _ => self.b.iconst(t, 0),
                            },
                        };
                        let fp = self.stepping.as_ref().expect("a step local is a state machine").frame;
                        self.b.store(x, fp, off as i64);
                    }
                    (Repr::Mem, v, _) => {
                        if let Some(o) = out {
                            self.store_val(o, v, rt);
                        }
                    }
                    _ => {}
                }
                self.step_done();
            }
            RetMode::Forbidden => {
                self.unsupported(pos, "return inside an item of together", &Ty::Unit);
            }
        }
    }

    /// `e?` / `e ? "说明"`。
    pub fn try_(&mut self, inner: &Expr, pos: Pos) -> V {
        let it = self.ty_of(inner);
        let v = self.expr(inner);
        if !matches!(it, Ty::Opt(_) | Ty::Res(..)) {
            // 类型不明（例如标准库的调用，已经报过）：不再重复报告。
            return v;
        }
        let (ok, payload, _) = self.unwrap_parts(v, &it);
        let okb = self.b.blk("try_ok");
        let bad = self.b.blk("try_err");
        self.b.brif(ok, okb, &[], bad, &[]);
        self.b.switch_to(bad);
        match self.try_ {
            TryMode::Return | TryMode::Branch { report: false, .. } => {
                let rt = self.ret_ty.clone();
                let rv = self.propagate(v, &it, &rt, pos);
                let done = self.break_trial(rv);
                match self.try_ {
                    _ if done => {}
                    TryMode::Branch { slot, .. } => {
                        let rv = self.carry_out(rv, &rt);
                        self.store_val(slot, rv, &rt);
                        let one = self.branch_error();
                        self.b.term_dead(Term::Return(vec![one]));
                    }
                    _ => {
                        let rv = self.hand_over(V { v: rv, place: false, fresh: v.fresh || v.place }, &rt);
                        self.emit_return(rv, &rt, pos)
                    }
                }
            }
            TryMode::Report | TryMode::Branch { report: true, .. } => {
                let msg = match &it {
                    Ty::Res(_, e) => {
                        let e = (**e).clone();
                        let ev = self.payload_err(v, &it);
                        self.format_one(ev, &e)
                    }
                    _ => self.text("the value is none"),
                };
                let s = self.b.slot(16, 8);
                self.b.store(msg.0, s, 0);
                self.b.store(msg.1, s, 8);
                let done = self.break_trial(Val::M(s));
                match self.try_ {
                    _ if done => {}
                    TryMode::Branch { slot, .. } => {
                        let v = self.carry_out(Val::M(s), &Ty::Str);
                        self.store_val(slot, v, &Ty::Str);
                        let one = self.branch_error();
                        self.b.term_dead(Term::Return(vec![one]));
                    }
                    _ => {
                        self.b.op0(Op::Host(Host::Report { text: msg.0, len: msg.1 }));
                        self.b.term_dead(Term::Cancel);
                    }
                }
            }
            TryMode::Forbidden => {
                self.unsupported(pos, "`?` in an undo, a compensate or a pay call", &Ty::Unit);
            }
        }
        self.b.switch_to(okb);
        V { v: payload, place: v.place, fresh: v.fresh }
    }

    /// 把 `?` 遇到的错误（或 none）变成所在函数要返回的值。
    fn propagate(&mut self, v: V, from: &Ty, rt: &Ty, pos: Pos) -> Val {
        match (from, rt) {
            (Ty::Opt(_), Ty::Opt(_)) => {
                let i = self.cx.tys.info(rt);
                Val::M(self.b.slot(i.size(), i.align()))
            }
            (Ty::Res(_, e), Ty::Res(_, f)) => {
                let (e, f) = ((**e).clone(), (**f).clone());
                let ev = self.payload_err(v, from);
                let ev = self.settle(V { v: ev, place: v.place, fresh: false }, &e);
                let fv = self.coerce(V::tmp(ev), &e, &f);
                self.make_tagged(rt, 1, &[(fv.v, f)])
            }
            _ => {
                let rt = rt.clone();
                self.unsupported(pos, "`?` here", &rt).v
            }
        }
    }

    // ------------------------------------------------------------ 带标签的值

    /// 造一个带标签的值：标签 `tag`，数据按分支的字段依次放好。
    pub fn make_tagged(&mut self, ty: &Ty, tag: i128, fields: &[(Val, Ty)]) -> Val {
        self.tagged_in(self.own, ty, tag, fields)
    }

    pub fn tagged_in(&mut self, own: Own, ty: &Ty, tag: i128, fields: &[(Val, Ty)]) -> Val {
        let i = self.cx.tys.info(ty);
        let s = self.b.slot(i.size(), i.align());
        if tag != 0 {
            let t = self.b.i32(tag);
            self.b.store(t, s, 0);
        }
        let offs: Vec<u64> = match &i.shape {
            Shape::Tagged { variants, .. } => variants.get(tag as usize).map(|(_, fs)| fs.iter().map(|f| f.offset()).collect()).unwrap_or_default(),
            _ => Vec::new(),
        };
        for ((v, t), off) in fields.iter().zip(offs) {
            let a = self.part_put(s, off, own, t);
            self.store_val(a, *v, t);
        }
        Val::M(s)
    }

    /// 把 `from` 类型的值用在需要 `to` 的地方：相同就不变；错误放进并列的错误类型、`Result` 的错误部分变宽时重新打标签。
    pub fn coerce(&mut self, v: V, from: &Ty, to: &Ty) -> V {
        if matches!(from, Ty::Never | Ty::Unknown) || matches!(to, Ty::Unknown) {
            return v;
        }
        let (fc, tc) = (self.cx.tys.canon(from), self.cx.tys.canon(to));
        if fc == tc {
            return v;
        }
        match to {
            Ty::Union(_) => {
                let tm = self.cx.tys.union_members(to);
                let tcs: Vec<String> = tm.iter().map(|m| self.cx.tys.canon(m)).collect();
                match from {
                    Ty::Union(_) => {
                        // 子集 → 全集：按标签逐个改。
                        let fm = self.cx.tys.union_members(from);
                        let src = self.to_mem(v.v, from);
                        let i = self.cx.tys.info(to);
                        let dst = self.b.slot(i.size(), i.align());
                        let tag = self.b.load(MType::I32, src, 0);
                        let end = self.b.blk("widened");
                        let mut cases = Vec::new();
                        let mut bodies = Vec::new();
                        for (k, m) in fm.iter().enumerate() {
                            let b = self.b.blk("member");
                            cases.push((k as i128, b));
                            bodies.push((b, m.clone()));
                        }
                        self.b.switch(tag, end, &cases);
                        let fp = self.payload_off(from);
                        let tp = self.payload_off(to);
                        for (b, m) in bodies {
                            self.b.switch_to(b);
                            let mc = self.cx.tys.canon(&m);
                            let j = tcs.iter().position(|c| *c == mc).unwrap_or(0);
                            let jt = self.b.i32(j as i128);
                            self.b.store(jt, dst, 0);
                            let n = self.size(&m);
                            let boxed = self.cx.tys.q.boxed(&m);
                            let s = self.part_addr(src, fp, boxed);
                            let d = self.part_put(dst, tp, self.own, &m);
                            self.b.memcpy(d, s, n);
                            self.b.jump(end, &[]);
                        }
                        self.b.switch_to(end);
                        V { v: Val::M(dst), place: false, fresh: v.fresh }
                    }
                    _ => {
                        let j = tcs.iter().position(|c| *c == fc).unwrap_or(0);
                        let val = self.make_tagged(to, j as i128, &[(v.v, from.clone())]);
                        V { v: val, place: false, fresh: v.fresh }
                    }
                }
            }
            Ty::Res(tt, te) => {
                let Ty::Res(ft, fe) = from else { return v };
                let (tt, te, ft, fe) = ((**tt).clone(), (**te).clone(), (**ft).clone(), (**fe).clone());
                let src = self.to_mem(v.v, from);
                let i = self.cx.tys.info(to);
                let dst = self.b.slot(i.size(), i.align());
                let tag = self.b.load(MType::I32, src, 0);
                let okb = self.b.blk("ok");
                let errb = self.b.blk("err");
                let end = self.b.blk("converted");
                let zero = self.b.i32(0);
                let is_ok = self.b.icmp(IntCC::Eq, tag, zero);
                self.b.brif(is_ok, okb, &[], errb, &[]);
                let fp = self.payload_off(from);
                let tp = self.payload_off(to);
                self.b.switch_to(okb);
                let boxed = self.cx.tys.q.boxed(&ft);
                let s = self.part_addr(src, fp, boxed);
                let x = self.load_val(s, &ft);
                let x = self.coerce(V::tmp(x), &ft, &tt);
                let d = self.part_put(dst, tp, self.own, &tt);
                self.store_val(d, x.v, &tt);
                self.b.jump(end, &[]);
                self.b.switch_to(errb);
                let one = self.b.i32(1);
                self.b.store(one, dst, 0);
                let boxed = self.cx.tys.q.boxed(&fe);
                let s = self.part_addr(src, fp, boxed);
                let x = self.load_val(s, &fe);
                let x = self.coerce(V::tmp(x), &fe, &te);
                let d = self.part_put(dst, tp, self.own, &te);
                self.store_val(d, x.v, &te);
                self.b.jump(end, &[]);
                self.b.switch_to(end);
                V { v: Val::M(dst), place: false, fresh: v.fresh }
            }
            Ty::Opt(tx) => {
                let Ty::Opt(fx) = from else { return v };
                let (tx, fx) = ((**tx).clone(), (**fx).clone());
                let (ok, payload, _) = self.unwrap_parts(v, from);
                let i = self.cx.tys.info(to);
                let dst = self.b.slot(i.size(), i.align());
                let some = self.b.blk("some");
                let end = self.b.blk("converted");
                self.b.brif(ok, some, &[], end, &[]);
                self.b.switch_to(some);
                let one = self.b.i32(1);
                self.b.store(one, dst, 0);
                let x = self.coerce(V::tmp(payload), &fx, &tx);
                let tp = self.payload_off(to);
                let d = self.part_put(dst, tp, self.own, &tx);
                self.store_val(d, x.v, &tx);
                self.b.jump(end, &[]);
                self.b.switch_to(end);
                V { v: Val::M(dst), place: false, fresh: v.fresh }
            }
            _ => v,
        }
    }

    // ------------------------------------------------------------ match

    /// 将一个分支的值交给汇合块。走不到汇合块的分支不影响所有权。
    fn branch_result(&mut self, x: &Expr, r: &Ty, end: Bid, slot: Option<Value>, dest: Option<Own>) -> bool {
        let v = self.towards(dest, x, r);
        if !self.b.live() {
            return true;
        }
        let val = self.settle(v, r);
        match (self.repr(r), val) {
            (Repr::Scalar(_), Val::S(s)) => self.b.jump(end, &[s]),
            (Repr::Mem, val) => {
                self.store_val(slot.expect("a result in memory has a slot"), val, r);
                self.b.jump(end, &[]);
            }
            _ => self.b.jump(end, &[]),
        }
        v.fresh || v.place
    }

    pub fn if_value(&mut self, arms: &[(Cond, Expr)], else_: &Expr, r: &Ty, dest: Option<Own>) -> V {
        let repr = self.repr(r);
        let (end, params) = match repr {
            Repr::Scalar(t) => self.b.block("endif", &[t]),
            _ => (self.b.blk("endif"), Vec::new()),
        };
        let slot = matches!(repr, Repr::Mem).then(|| {
            let i = self.cx.tys.info(r);
            self.b.slot(i.size(), i.align())
        });
        let mut fresh = true;
        for (c, x) in arms {
            let yes = self.b.blk("then");
            let no = self.b.blk("elif");
            self.push();
            self.cond_to(c, yes, no, |me| me.changed_by([x]));
            fresh &= self.branch_result(x, r, end, slot, dest);
            self.pop();
            self.b.switch_to(no);
        }
        fresh &= self.branch_result(else_, r, end, slot, dest);
        self.b.switch_to(end);
        match (repr, slot) {
            (Repr::Scalar(_), _) => V { v: Val::S(params[0]), place: false, fresh },
            (Repr::Mem, Some(s)) => V { v: Val::M(s), place: false, fresh },
            _ => V::z(),
        }
    }

    /// `match`：`result` 为 `None` 时是语句，各分支的值不要。
    pub fn match_(&mut self, scrutinee: &Expr, arms: &[Arm], result: Option<&Ty>, dest: Option<Own>) -> V {
        let st = self.ty_of(scrutinee);
        let sv = self.expr(scrutinee);
        // 条件失败仍要看后面的分支，先保护所有条件共用的那一份。
        let source = self.steady(sv, scrutinee, &st, |me| me.changed_by(arms.iter().filter_map(|a| a.guard.as_ref())));
        let mut sv = source.v;
        let mut saddr = match self.repr(&st) {
            Repr::Mem => Some(self.to_mem(sv, &st)),
            _ => None,
        };
        // 状态机里条件可能停下来等，等完还要接着看后面的分支：被匹配的值放进帧里，每个分支重新取。
        let kept = (self.frame.is_some() && arms.iter().any(|a| a.guard.is_some())).then(|| {
            let l = self.storage(&st);
            let a = self.local_addr(&l).expect("it has an address in the frame");
            self.store_val(a, sv, &st);
            l
        });
        let rrepr = result.map(|r| self.repr(r));
        let (end, end_vals) = match rrepr {
            Some(Repr::Scalar(t)) => {
                let (b, vs) = self.b.block("matched", &[t]);
                (b, vs)
            }
            _ => (self.b.blk("matched"), Vec::new()),
        };
        let rslot = match (rrepr, result) {
            (Some(Repr::Mem), Some(r)) => {
                let i = self.cx.tys.info(r);
                Some(self.b.slot(i.size(), i.align()))
            }
            _ => None,
        };
        // 每个分支的结果都是新做的（或者下面 `settle` 复制出来的），整个结果才算新做的。
        let mut fresh = true;
        for arm in arms {
            let next = self.b.blk("arm");
            self.push();
            if let Some(a) = kept.as_ref().and_then(|l| self.local_addr(l)) {
                sv = self.load_val(a, &st);
                saddr = saddr.map(|_| a);
            }
            let changes = match &arm.body {
                ArmBody::Expr(x) => self.changed_by([x]),
                ArmBody::Block(b) => self.changed_by_block(b),
            };
            let (v, loan) = self.binding_source(V { v: sv, ..source }, scrutinee, &st, changes);
            let addr = match v.v { Val::M(a) => Some(a), _ => saddr };
            self.pattern(&arm.pat, v.v, addr, &st, next);
            self.mark_parts(loan, scrutinee);
            if let Some(g) = &arm.guard {
                let c = self.cond(g);
                let ok = self.b.blk("guard");
                self.b.brif(c, ok, &[], next, &[]);
                self.b.switch_to(ok);
            }
            match &arm.body {
                ArmBody::Expr(x) => match result {
                    Some(r) => {
                        fresh &= self.branch_result(x, r, end, rslot, dest);
                    }
                    None => {
                        self.expr(x);
                        self.b.jump(end, &[]);
                    }
                },
                ArmBody::Block(bl) => {
                    self.block(bl);
                    if self.b.live() {
                        match (rrepr, result) {
                            (Some(Repr::Scalar(_)), Some(r)) => {
                                let d = self.dummy(r);
                                if let Val::S(s) = d.v {
                                    self.b.jump(end, &[s]);
                                }
                            }
                            _ => self.b.jump(end, &[]),
                        }
                    }
                }
            }
            self.pop();
            self.b.switch_to(next);
        }
        self.fail_text("match has no matching case");
        self.b.switch_to(end);
        match (rrepr, rslot) {
            (Some(Repr::Scalar(_)), _) => V { v: Val::S(end_vals[0]), place: false, fresh },
            (Some(Repr::Mem), Some(s)) => V { v: Val::M(s), place: false, fresh },
            _ => V::z(),
        }
    }

    /// 检查模式：不匹配就跳到 `fail`；匹配时把绑定放进当前作用域。
    fn pattern(&mut self, p: &Pattern, v: Val, addr: Option<Value>, ty: &Ty, fail: Bid) {
        match p {
            Pattern::Wild(_) => {}
            Pattern::Lit(e) => {
                let c = if let ExprKind::Bool(bv) = &e.kind {
                    let Val::S(x) = v else { return };
                    let k = self.b.i8(i128::from(*bv));
                    self.b.icmp(IntCC::Eq, x, k)
                } else {
                    let lt = self.ty_of(e);
                    let lv = self.expr(e);
                    let lv = self.coerce(lv, &lt, ty);
                    self.equal(v, lv.v, ty)
                };
                let ok = self.b.blk("lit");
                self.b.brif(c, ok, &[], fail, &[]);
                self.b.switch_to(ok);
            }
            Pattern::Range { lo, hi, incl } => {
                let (Val::S(x), Val::S(a), Val::S(b)) = (v, self.expr_to(lo, ty).v, self.expr_to(hi, ty).v) else { return };
                let signed = matches!(self.cx.tys.strip(ty), Ty::Int(k) if k.signed());
                let (ge, le, lt) = if signed { (IntCC::Sge, IntCC::Sle, IntCC::Slt) } else { (IntCC::Uge, IntCC::Ule, IntCC::Ult) };
                let low = self.b.icmp(ge, x, a);
                let high = self.b.icmp(if *incl { le } else { lt }, x, b);
                let c = self.b.bin(BinaryOp::Band, low, high);
                let ok = self.b.blk("range");
                self.b.brif(c, ok, &[], fail, &[]);
                self.b.switch_to(ok);
            }
            Pattern::Record { fields, .. } => {
                let st = self.cx.tys.strip(ty);
                let addr = match addr {
                    Some(a) => a,
                    None => self.to_mem(v, ty),
                };
                let Shape::Record(all) = self.cx.tys.info(&st).shape.clone() else { return };
                for (n, p) in fields {
                    let Some(f) = all.iter().find(|f| f.name == n.name) else { continue };
                    let fa = self.part_addr(addr, f.offset(), f.boxed);
                    self.pattern_at(p, fa, &f.ty, fail, f.boxed);
                }
            }
            Pattern::List { items, rest, .. } => {
                let (Val::S(hdr), Ty::List(et)) = (v, self.cx.tys.strip(ty)) else { return };
                let len = self.call_rt("x.rt.list_len", &[hdr], &[MType::I64])[0];
                let n = self.b.i64(items.len() as i128);
                let c = self.b.icmp(if rest.is_some() { IntCC::Sge } else { IntCC::Eq }, len, n);
                let ok = self.b.blk("items");
                self.b.brif(c, ok, &[], fail, &[]);
                self.b.switch_to(ok);
                let es = self.size(&et);
                let es = self.b.i64(i128::from(es));
                let at = rest.as_ref().map_or(items.len(), |r| r.0);
                for (k, p) in items.iter().enumerate() {
                    let i = if k < at {
                        self.b.i64(k as i128)
                    } else {
                        let back = self.b.i64((items.len() - k) as i128);
                        self.b.bin(BinaryOp::Isub, len, back)
                    };
                    let a = self.item_at(hdr, i, es);
                    self.pattern_at(p, a, &et, fail, false);
                }
                if let Some((_, Some(name))) = rest {
                    let from = self.b.i64(at as i128);
                    let m = self.b.bin(BinaryOp::Isub, len, n);
                    let out = self.part(hdr, from, m, &et);
                    self.bind_const(&name.name, ty, V::fresh(Val::S(out)));
                }
            }
            Pattern::Or(ps) => {
                // 各个模式把绑定的值放进同一处，再到一起。
                let done = self.b.blk("either");
                let mut ids = Vec::new();
                self.bound(&ps[0], &mut ids);
                let names: Vec<(String, Local, Ty)> = ids
                    .into_iter()
                    .map(|id| {
                        let t = self.sub(&self.cx.typed.binds.get(&key(id)).cloned().unwrap_or(Ty::Unknown));
                        (id.name.clone(), self.storage(&t), t)
                    })
                    .collect();
                for (k, p) in ps.iter().enumerate() {
                    let other = if k + 1 == ps.len() { fail } else { self.b.blk("or") };
                    self.push();
                    self.pattern(p, v, addr, ty, other);
                    let got = self.scopes.last().cloned().unwrap_or_default();
                    for (n, l, t) in &names {
                        let Some(b) = got.iter().find(|b| b.name == *n) else { continue };
                        let x = match &b.local {
                            Local::Val(x) => *x,
                            other => {
                                let a = self.local_addr(other).expect("it has an address");
                                self.load_val(a, t)
                            }
                        };
                        let a = self.local_addr(l).expect("it has an address");
                        self.store_val(a, x, t);
                    }
                    self.pop();
                    self.b.jump(done, &[]);
                    if k + 1 < ps.len() {
                        self.b.switch_to(other);
                    }
                }
                self.b.switch_to(done);
                for (n, l, t) in names {
                    self.bind(&n, l, t, false);
                }
            }
            Pattern::Name { path, args } => {
                let pr = self.cx.typed.pats.get(&key(p)).cloned();
                let last = &path.last().expect("a pattern has at least one part").name;
                match pr {
                    Some(PatRef::Bind) | None => {
                        self.bind_const(last, ty, V::tmp(v));
                    }
                    Some(PatRef::Ctor { qual, name }) => {
                        let st = self.cx.tys.strip(ty);
                        let addr = match addr {
                            Some(a) => a,
                            None => self.to_mem(v, ty),
                        };
                        // 错误并集：先按成员的标签找到这个分支所在的选择。
                        let (addr, ct) = if let Ty::Union(_) = st {
                            let ms = self.cx.tys.union_members(&st);
                            let mut found = None;
                            for (k, m) in ms.iter().enumerate() {
                                if let Some(q) = &qual {
                                    if !matches!(m, Ty::Adt(id, _) if id == q) {
                                        continue;
                                    }
                                }
                                if prelude_err(m) == Some(name.as_str()) || self.cx.tys.variant_index(m, &name).is_some() {
                                    found = Some((k, m.clone()));
                                    break;
                                }
                            }
                            let Some((k, m)) = found else {
                                self.b.jump(fail, &[]);
                                let d = self.b.blk("dead");
                                self.b.switch_to(d);
                                return;
                            };
                            let tag = self.b.load(MType::I32, addr, 0);
                            let kv = self.b.i32(k as i128);
                            let c = self.b.icmp(IntCC::Eq, tag, kv);
                            let ok = self.b.blk("member");
                            self.b.brif(c, ok, &[], fail, &[]);
                            self.b.switch_to(ok);
                            let pu = self.payload_off(&st);
                            { let boxed = self.cx.tys.q.boxed(&m); (self.part_addr(addr, pu, boxed), m) }
                        } else {
                            (addr, st.clone())
                        };
                        // 预置的错误只有一个值，没有标签。
                        if prelude_err(&ct) == Some(name.as_str()) {
                            return;
                        }
                        let Some(vi) = self.cx.tys.variant_index(&ct, &name) else {
                            self.b.jump(fail, &[]);
                            let d = self.b.blk("dead");
                            self.b.switch_to(d);
                            return;
                        };
                        let tag = self.b.load(MType::I32, addr, 0);
                        let kv = self.b.i32(vi as i128);
                        let c = self.b.icmp(IntCC::Eq, tag, kv);
                        let ok = self.b.blk("variant");
                        self.b.brif(c, ok, &[], fail, &[]);
                        self.b.switch_to(ok);
                        let fields = match &self.cx.tys.info(&ct).shape {
                            Shape::Tagged { variants, .. } => variants[vi].1.clone(),
                            _ => Vec::new(),
                        };
                        for (sp, f) in args.iter().flatten().zip(fields) {
                            let fa = self.part_addr(addr, f.offset(), f.boxed);
                            self.pattern_at(sp, fa, &f.ty, fail, f.boxed);
                        }
                    }
                }
            }
        }
    }

    /// 一个模式绑定的名字。
    fn bound<'p>(&self, p: &'p Pattern, out: &mut Vec<&'p Ident>) {
        match p {
            Pattern::Name { path, args: None } if path.len() == 1 && !matches!(self.cx.typed.pats.get(&key(p)), Some(PatRef::Ctor { .. })) => out.push(&path[0]),
            Pattern::List { rest: Some((_, Some(id))), .. } => out.push(id),
            // 各个绑定的名字一样，看第一个就够了。
            Pattern::Or(ps) => return self.bound(&ps[0], out),
            _ => {}
        }
        p.parts().into_iter().for_each(|x| self.bound(x, out));
    }

    /// 检查放在 `addr` 的值。
    fn pattern_at(&mut self, p: &Pattern, addr: Value, ty: &Ty, fail: Bid, boxed: bool) {
        let v = self.load_val(addr, ty);
        let at = matches!(self.repr(ty), Repr::Mem).then_some(addr);
        self.pattern(p, v, at, ty, fail);
        if boxed && matches!(p, Pattern::Name { args: None, .. })
            && !matches!(self.cx.typed.pats.get(&key(p)), Some(PatRef::Ctor { .. })) {
            self.note_box(v);
        }
    }

    // ------------------------------------------------------------ 比较

    /// 两个同类型的值是否相等（`i8`）。
    pub fn equal(&mut self, a: Val, b: Val, ty: &Ty) -> Value {
        let st = self.cx.tys.strip(ty);
        match (self.repr(&st), a, b) {
            (Repr::Zero, _, _) => self.b.i8(1),
            (Repr::Scalar(t), Val::S(x), Val::S(y)) => {
                if t.is_float() {
                    self.b.op1(Op::Fcmp { cond: FloatCC::Eq, a: x, b: y }, MType::I8)
                } else if matches!(st, Ty::List(_) | Ty::Map(..)) {
                    let f = self.helper_eq(&st);
                    let sa = self.to_mem(a, &st);
                    let sb = self.to_mem(b, &st);
                    self.b.call(&f, &[sa, sb], &[MType::I8])[0]
                } else {
                    self.b.icmp(IntCC::Eq, x, y)
                }
            }
            _ => {
                let f = self.helper_eq(&st);
                let sa = self.to_mem(a, &st);
                let sb = self.to_mem(b, &st);
                self.b.call(&f, &[sa, sb], &[MType::I8])[0]
            }
        }
    }
}

/// 一个位置：内存地址和它的主人。
#[derive(Debug, Clone, Copy)]
pub struct PlaceV {
    pub addr: Value,
    pub own: Own,
}
